//! Playnite-style "Download metadata" engine shared by `Edit details` and
//! `Add game` (sideload & emulator): searches Libretro Thumbnails (keyless,
//! cached per system), LaunchBox (when its local index is ready), Steam
//! (keyless), IGDB (when enabled), and SteamGridDB (when an API key is
//! configured), then resolves metadata and artwork in parallel so the user can
//! preview and apply everything in one step. When no structured source matches,
//! an inline Web images fallback lets the user pick Cover, Banner, and Shortcut
//! icon directly inside the dialog.

mod preview;
mod resolve;
pub(crate) mod search;
mod standalone;
#[cfg(test)]
mod tests;
mod ui;
pub(crate) mod web_fallback;
mod web_ui;

pub use standalone::open_metadata_fetch_dialog;

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::SharedString;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task, Window,
};
use irori_extras::gamedb::GameDbGame;
use irori_extras::igdb::IgdbGame;
use irori_extras::libretro_thumbs::ThumbMatch;
use irori_extras::lutris::LutrisGame;
use irori_extras::web_images::WebImage;
use irori_ui::i18n::t;
use irori_ui::store_ports::emulation::LaunchBoxGame;
use irori_ui::store_ports::emulation::LaunchBoxStatus;
use irori_ui::{backend, models};

use super::steamgrid::{ArtKind, ArtPicker};
use super::{labeled_input, subscribe_enter, text};
use resolve::resolve_candidate;
use search::{SearchParams, search_candidates};
use web_fallback::WebSlot;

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
        // All 6 artwork slots are available in both EditGame and Sideload modes.
        &[0, 1, 2, 3, 4, 5]
    }
}

/// Context passed from the parent dialog (`Edit details`, `Add game`, or standalone modal).
#[derive(Debug, Clone, Default)]
pub struct ExistingMetadata {
    /// Target game ID when editing or fixing an existing library game.
    pub game_id: Option<irori_core::GameId>,
    pub linked_steam_app: Option<u32>,
    /// Local `.exe` path (when known), used to extract the game's own icon automatically.
    pub exe_path: Option<PathBuf>,
    /// True when fetching metadata for an emulated console/retro game.
    pub emulated: bool,
    /// Selected emulated system id (for example `"gb"` or `"snes"`), when known.
    pub rom_system: Option<String>,
    /// Fields already populated on the target game (left unchecked by default in Step 2).
    pub has_title: bool,
    pub has_developer: bool,
    pub has_publisher: bool,
    pub has_genres: bool,
    pub has_release_date: bool,
    pub has_description: bool,
    pub has_series: bool,
    pub has_themes: bool,
    pub has_art: [bool; 6],
}

/// Payload emitted when the user clicks "Apply metadata".
#[derive(Debug, Clone, Default)]
pub struct FetchedMetadata {
    pub matched_name: String,
    pub source_label: String,
    pub year: Option<u32>,
    pub thumb_url: Option<String>,
    pub exact_match: bool,
    pub title: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Option<Vec<String>>,
    pub release_date: Option<String>,
    pub description: Option<String>,
    pub series: Option<String>,
    pub themes: Option<Vec<String>>,
    pub screenshots: Option<Vec<String>>,
    pub steam_app_id: Option<u32>,
    pub igdb_id: Option<u64>,
    pub gamedb_id: Option<u64>,
    pub launchbox_id: Option<u32>,
    pub lutris_slug: Option<String>,
    /// Emulated system selected inside the fetcher (synced back to `Add game`).
    pub rom_system: Option<String>,
    /// Selected artwork URLs in [`ART_SLOTS`] order.
    pub art: [Option<String>; 6],
}

impl FetchedMetadata {
    /// Count of populated artwork slots in this payload.
    pub fn art_count(&self) -> usize {
        self.art
            .iter()
            .filter(|u| u.as_deref().is_some_and(|s| !s.trim().is_empty()))
            .count()
    }

    /// Count of populated non-artwork detail fields in this payload.
    pub fn detail_count(&self) -> usize {
        usize::from(
            self.developer
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
        ) + usize::from(
            self.publisher
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
        ) + usize::from(self.genres.as_ref().is_some_and(|g| !g.is_empty()))
            + usize::from(
                self.release_date
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
            )
            + usize::from(
                self.description
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
            )
            + usize::from(self.series.as_deref().is_some_and(|s| !s.trim().is_empty()))
            + usize::from(self.themes.as_ref().is_some_and(|t| !t.is_empty()))
    }
}

/// Events emitted by [`MetadataFetcher`] to its host dialog.
#[derive(Debug, Clone)]
pub enum MetadataFetchEvent {
    Applied(Box<FetchedMetadata>),
    /// Open the full art picker directly on the Web tab for custom queries.
    SearchWeb(String),
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FetchSource {
    #[default]
    All,
    Libretro,
    LaunchBox,
    Steam,
    GameDb,
    Igdb,
    Lutris,
    SteamGridDb,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Candidate {
    pub source: FetchSource,
    pub title: String,
    pub year: Option<u32>,
    pub subtitle: Option<String>,
    pub thumb_url: Option<String>,
    pub steam_app_id: Option<u32>,
    pub igdb_game: Option<IgdbGame>,
    pub gamedb_id: Option<u64>,
    pub gamedb_game: Option<GameDbGame>,
    pub lutris_game: Option<LutrisGame>,
    pub sgdb_id: Option<u64>,
    pub libretro_match: Option<ThumbMatch>,
    pub launchbox_game: Option<LaunchBoxGame>,
    pub rom_system: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct FetchedArt {
    pub url: String,
    pub source: SharedString,
}

impl FetchedArt {
    pub(crate) fn new(url: String, source: impl Into<SharedString>) -> Self {
        Self {
            url,
            source: source.into(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ResolvedBundle {
    pub title: String,
    pub year: Option<u32>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Vec<String>,
    pub release_date: Option<String>,
    pub description: Option<String>,
    pub series: Option<String>,
    pub themes: Vec<String>,
    pub screenshots: Vec<String>,
    pub steam_app_id: Option<u32>,
    pub igdb_id: Option<u64>,
    pub gamedb_id: Option<u64>,
    pub launchbox_id: Option<u32>,
    pub lutris_slug: Option<String>,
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
    pub description: bool,
    pub series: bool,
    pub themes: bool,
}

pub(crate) enum FetcherStep {
    Search,
    Resolving(String),
    Preview(Box<ResolvedBundle>),
}

#[derive(Default)]
pub(crate) struct WebFallbackState {
    pub slot: WebSlot,
    pub results: [Option<Vec<WebImage>>; 3],
    pub selected: [Option<String>; 3],
    pub loading: bool,
    pub error: Option<String>,
    _task: Option<Task<()>>,
}

/// Inline Playnite-style metadata & artwork fetcher.
pub struct MetadataFetcher {
    pub(crate) mode: FetcherMode,
    pub(crate) existing: ExistingMetadata,
    pub(crate) search: Entity<InputState>,
    pub(crate) source: FetchSource,
    pub(crate) has_sgdb: bool,
    pub(crate) has_igdb: bool,
    pub(crate) has_gamedb: bool,
    pub(crate) has_lutris: bool,
    pub(crate) has_launchbox: bool,
    pub(crate) searching: bool,
    pub(crate) searched_once: bool,
    pub(crate) last_searched_query: String,
    pub(crate) error: Option<String>,
    pub(crate) candidates: Vec<Candidate>,
    pub(crate) step: FetcherStep,
    pub(crate) field_checks: FieldChecks,
    pub(crate) art_checks: [bool; 6],
    pub(crate) desc_expanded: bool,
    pub(crate) web: WebFallbackState,
    pub(crate) slot_picker: Option<(usize, Entity<ArtPicker>)>,
    pub(crate) slot_picker_sub: Option<Subscription>,
    pub(crate) images: Entity<irori_ui::art::LruImageCache>,
    pub(crate) focus: FocusHandle,
    _task: Option<Task<()>>,
    _debounce_task: Option<Task<()>>,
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
        Self::with_prefetched_candidates(mode, initial_query, existing, Vec::new(), window, cx)
    }

    pub(crate) fn with_prefetched_candidates(
        mode: FetcherMode,
        initial_query: &str,
        existing: ExistingMetadata,
        prefetched: Vec<Candidate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = labeled_input(
            t("library.meta_fetch.search_placeholder"),
            Some(initial_query.to_owned()),
            window,
            cx,
        );
        let b = backend(cx);
        let app = &models(cx).settings.read(cx).app;
        let has_sgdb = b.cached_steamgrid_api_key().is_some();
        let has_igdb = app.igdb;
        let has_gamedb = app.gamedb;
        let has_lutris = app.lutris;
        let has_launchbox = if existing.emulated {
            crate::emulation_store(cx)
                .is_some_and(|s| s.launchbox_status() == LaunchBoxStatus::Ready)
        } else {
            b.launchbox_pc_ready()
        };

        let store = irori_ui::art::art_store(cx);
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            subscribe_enter(&search, window, cx, Self::on_search_enter),
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.on_search_change(window, cx);
                }
            }),
        ];

        let use_prefetched = !prefetched.is_empty() && !initial_query.trim().is_empty();
        let mut this = Self {
            mode,
            existing,
            search,
            source: FetchSource::All,
            has_sgdb,
            has_igdb,
            has_gamedb,
            has_lutris,
            has_launchbox,
            searching: false,
            searched_once: use_prefetched,
            last_searched_query: if use_prefetched {
                initial_query.trim().to_owned()
            } else {
                String::new()
            },
            error: None,
            candidates: if use_prefetched {
                prefetched
            } else {
                Vec::new()
            },
            step: FetcherStep::Search,
            field_checks: FieldChecks::default(),
            art_checks: [false; 6],
            desc_expanded: false,
            web: WebFallbackState::default(),
            slot_picker: None,
            slot_picker_sub: None,
            images: irori_ui::art::LruImageCache::new(32, cx),
            focus: cx.focus_handle(),
            _task: None,
            _debounce_task: None,
            _subscriptions: subscriptions,
        };
        if !use_prefetched && !initial_query.trim().is_empty() {
            this.run_search(window, cx);
        }
        this
    }

    fn on_search_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let query = self.query_text(cx);
        if query.is_empty() {
            self._debounce_task = None;
            self._task = None;
            self.candidates.clear();
            self.searching = false;
            self.searched_once = false;
            self.last_searched_query.clear();
            self.error = None;
            cx.notify();
            return;
        }
        if self.has_gamedb && query.chars().count() >= 2 {
            let b = backend(cx);
            let q = query.clone();
            irori_ui::state::run_infallible(cx, async move {
                b.prefetch_gamedb_bucket(&q).await;
            })
            .detach();
        }
        if query.chars().count() < 3 || query == self.last_searched_query {
            self._debounce_task = None;
            return;
        }
        let expected = query;
        self._debounce_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                if this.query_text(cx) == expected && this.last_searched_query != expected {
                    this.run_search(window, cx);
                }
            }) {
                tracing::debug!("debounced metadata search skipped: {e:#}");
            }
        }));
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.search.focus_handle(cx).focus(window, cx);
    }

    pub(crate) fn query_text(&self, cx: &App) -> String {
        text(&self.search, cx)
    }

    pub(crate) fn selected_rom_system(&self, _cx: &App) -> Option<String> {
        self.existing.rom_system.clone()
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
            self.has_gamedb,
            self.has_lutris,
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
        self.web = WebFallbackState {
            slot: self.web.slot,
            ..Default::default()
        };
    }

    pub(crate) fn spawn_update<F, T>(
        task: F,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) -> Task<()>
    where
        F: std::future::Future<Output = T> + 'static,
        T: 'static,
    {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                on_done(this, result, window, cx);
                cx.notify();
            });
        })
    }

    pub(crate) fn on_search_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query_text(cx);
        if !self.searching
            && !self.candidates.is_empty()
            && !query.is_empty()
            && query == self.last_searched_query
        {
            self.pick_candidate(0, window, cx);
            return;
        }
        self.run_search(window, cx);
    }

    pub(crate) fn run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query_text(cx);
        self.reset_web_fallback();
        if query.is_empty() {
            self.candidates.clear();
            self.error = None;
            self.searching = false;
            self.searched_once = false;
            self.last_searched_query.clear();
            cx.notify();
            return;
        }
        self.last_searched_query = query.clone();
        self._debounce_task = None;
        self.searching = true;
        self.error = None;
        self.step = FetcherStep::Search;
        cx.notify();

        let b = backend(cx);
        let params = SearchParams {
            sgdb_key: b.cached_steamgrid_api_key(),
            backend: b,
            emulation_store: crate::emulation_store(cx),
            query,
            source: self.source,
            language: irori_ui::i18n::language(),
            igdb_on: self.has_igdb,
            gamedb_on: self.has_gamedb,
            lutris_on: self.has_lutris,
            emulated: self.existing.emulated,
            gamedb_hydrate: 2,
            gamedb_limit: 8,
            gamedb_stop_after_exact: false,
            rom_system: self.selected_rom_system(cx),
            has_launchbox: self.has_launchbox,
            linked_app: self.existing.linked_steam_app,
        };

        let task = irori_ui::run(cx, async move { search_candidates(params).await });
        self._task = Some(Self::spawn_update(
            task,
            window,
            cx,
            |this, result, w, cx| {
                this.searching = false;
                this.searched_once = true;
                match result {
                    Ok(list) => {
                        let empty = list.is_empty();
                        this.candidates = list;
                        this.error = None;
                        if empty && !cfg!(test) {
                            this.load_web_slot(this.web.slot, w, cx);
                        }
                    }
                    Err(e) => {
                        this.candidates.clear();
                        this.error = Some(format!("{e:#}"));
                    }
                }
            },
        ));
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
        self.step = FetcherStep::Resolving(candidate.title.clone());
        self.desc_expanded = false;
        self.error = None;
        cx.notify();

        let b = backend(cx);
        let language = irori_ui::i18n::language();
        let sgdb_key = b.cached_steamgrid_api_key();
        let exe_path = self.existing.exe_path.clone();
        let emulated = self.existing.emulated;
        let task = irori_ui::run(cx, async move {
            let mut bundle = Box::pin(resolve_candidate(
                b, candidate, language, sgdb_key, emulated,
            ))
            .await?;
            if bundle.art[5].is_none()
                && let Some(exe) = exe_path
                    .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
                && let Ok(png) = irori_extras::shortcuts::icon::extract_custom_exe_icon(&exe).await
            {
                bundle.art[5] = Some(FetchedArt::new(png.to_string_lossy().into_owned(), ".exe"));
            }
            Ok(bundle)
        });
        self._task = Some(Self::spawn_update(
            task,
            window,
            cx,
            |this, result, window, cx| match result {
                Ok(bundle) => {
                    this.init_checks(&bundle);
                    this.step = FetcherStep::Preview(Box::new(bundle));
                    this.focus.focus(window, cx);
                }
                Err(e) => {
                    this.step = FetcherStep::Search;
                    this.error = Some(format!("{e:#}"));
                }
            },
        ));
    }

    fn available_fields(&self, b: &ResolvedBundle) -> FieldChecks {
        FieldChecks {
            title: !b.title.is_empty(),
            developer: b.developer.is_some(),
            publisher: b.publisher.is_some(),
            genres: !b.genres.is_empty(),
            release_date: b.release_date.is_some(),
            description: b
                .description
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
            series: b.series.as_deref().is_some_and(|s| !s.trim().is_empty()),
            themes: !b.themes.is_empty(),
        }
    }

    fn init_checks(&mut self, b: &ResolvedBundle) {
        let a = self.available_fields(b);
        let e = &self.existing;
        // Smart default: pre-check only fields currently missing on the game so
        // store titles or user data are never overwritten accidentally.
        self.field_checks = FieldChecks {
            title: a.title && !e.has_title,
            developer: a.developer && !e.has_developer,
            publisher: a.publisher && !e.has_publisher,
            genres: a.genres && !e.has_genres,
            release_date: a.release_date && !e.has_release_date,
            description: a.description && !e.has_description,
            series: a.series && !e.has_series,
            themes: a.themes && !e.has_themes,
        };
        self.art_checks = [false; 6];
        for &ix in self.mode.slot_indices() {
            self.art_checks[ix] = b.art[ix].is_some() && !e.has_art[ix];
        }
        // If every available field was already present (e.g. fixing a bad match),
        // fall back to selecting available fields so Apply works in one press.
        if self.selected_count(b) == 0 {
            self.field_checks = a;
            for &ix in self.mode.slot_indices() {
                self.art_checks[ix] = b.art[ix].is_some();
            }
        }
    }

    pub(crate) fn selected_count(&self, b: &ResolvedBundle) -> usize {
        let (f, a) = (self.field_checks, self.available_fields(b));
        let fields = [
            f.title && a.title,
            f.developer && a.developer,
            f.publisher && a.publisher,
            f.genres && a.genres,
            f.release_date && a.release_date,
            f.description && a.description,
            f.series && a.series,
            f.themes && a.themes,
        ];
        fields.into_iter().filter(|&on| on).count()
            + self
                .mode
                .slot_indices()
                .iter()
                .filter(|&&ix| self.art_checks[ix] && b.art[ix].is_some())
                .count()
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
        cx.emit(MetadataFetchEvent::Applied(Box::new(FetchedMetadata {
            matched_name: b.title.clone(),
            source_label: b.source_label.clone(),
            year: b.year,
            thumb_url: b.art[0].as_ref().map(|a| a.url.clone()),
            exact_match: true,
            title: (f.title && !b.title.is_empty()).then(|| b.title.clone()),
            developer: f.developer.then(|| b.developer.clone()).flatten(),
            publisher: f.publisher.then(|| b.publisher.clone()).flatten(),
            genres: (f.genres && !b.genres.is_empty()).then(|| b.genres.clone()),
            release_date: f.release_date.then(|| b.release_date.clone()).flatten(),
            description: f.description.then(|| b.description.clone()).flatten(),
            series: f.series.then(|| b.series.clone()).flatten(),
            themes: (f.themes && !b.themes.is_empty()).then(|| b.themes.clone()),
            screenshots: (!b.screenshots.is_empty()).then(|| b.screenshots.clone()),
            // Pin matched source IDs silently without exposing technical ID checkboxes.
            steam_app_id: b.steam_app_id,
            igdb_id: b.igdb_id,
            gamedb_id: b.gamedb_id,
            launchbox_id: b.launchbox_id,
            lutris_slug: b.lutris_slug.clone(),
            rom_system: b
                .rom_system
                .clone()
                .or_else(|| self.selected_rom_system(cx)),
            art,
        })));
    }
}
