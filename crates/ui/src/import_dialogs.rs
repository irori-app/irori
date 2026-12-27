//! Cross-feature DTOs and hooks connecting `feature-library` and `feature-import-dialogs`
//! (sideload, Lutris script installer, metadata fetcher, online art picker, and add-folder).

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{AnyView, App, Global, SharedString, Window};
use irori_core::GameId;

use crate::{BackendTask, backend, store_ports};

/// Which artwork to pick in the online art picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtKind {
    Cover,
    Square,
    Wide,
    Background,
    Logo,
    Icon,
}

/// Canonical artwork slot order shared across `Edit details` and `MetadataFetcher`.
pub const ART_SLOTS: [ArtKind; 6] = [
    ArtKind::Cover,
    ArtKind::Square,
    ArtKind::Wide,
    ArtKind::Background,
    ArtKind::Logo,
    ArtKind::Icon,
];

/// Where the online art picker searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtSource {
    All,
    Steam,
    GameDb,
    SteamGridDb,
    Igdb,
    LaunchBox,
    Lutris,
    Vndb,
    Web,
    ScreenScraper,
}

/// Which parent dialog hosts a `MetadataFetcher`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetcherMode {
    EditGame,
    Sideload,
}

impl FetcherMode {
    pub fn slot_indices(self) -> &'static [usize] {
        &[0, 1, 2, 3, 4, 5]
    }
}

/// Context passed from a parent dialog (`Edit details`, `Add game`, or standalone modal).
#[derive(Debug, Clone, Default)]
pub struct ExistingMetadata {
    pub game_id: Option<GameId>,
    pub linked_steam_app: Option<u32>,
    pub exe_path: Option<PathBuf>,
    pub emulated: bool,
    pub rom_system: Option<String>,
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
    pub vndb_id: Option<String>,
    pub wiki_url: Option<String>,
    pub rom_system: Option<String>,
    pub art: [Option<String>; 6],
}

impl FetchedMetadata {
    pub fn art_count(&self) -> usize {
        self.art
            .iter()
            .filter(|u| u.as_deref().is_some_and(|s| !s.trim().is_empty()))
            .count()
    }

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

/// Request to build an embedded online art picker view inside a parent modal.
pub struct ArtPickerRequest {
    pub kind: ArtKind,
    pub game_id: Option<GameId>,
    pub query: String,
    pub initial_source: Option<ArtSource>,
}

/// Outcome emitted by an embedded `MetadataFetcher` view.
pub enum MetadataFetchOutcome {
    Applied(Box<FetchedMetadata>),
    SearchWeb(String),
    Cancelled,
}

pub type ArtPickerDoneFn = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;
pub type MetadataFetchDoneFn = Rc<dyn Fn(MetadataFetchOutcome, &mut Window, &mut App)>;

type EmbedArtPickerFn = Arc<
    dyn Fn(ArtPickerRequest, ArtPickerDoneFn, &mut Window, &mut App) -> (SharedString, AnyView)
        + Send
        + Sync,
>;
type EmbedMetadataFetcherFn = Arc<
    dyn Fn(
            FetcherMode,
            String,
            ExistingMetadata,
            MetadataFetchDoneFn,
            &mut Window,
            &mut App,
        ) -> AnyView
        + Send
        + Sync,
>;

type OpenDialogFn = Arc<dyn Fn(&mut Window, &mut App) + Send + Sync>;
type OpenFolderDialogFn = Arc<dyn Fn(PathBuf, Option<String>, &mut Window, &mut App) + Send + Sync>;
type OpenPathDialogFn = Arc<dyn Fn(PathBuf, &mut Window, &mut App) + Send + Sync>;
type OpenPathsDialogFn = Arc<dyn Fn(Vec<PathBuf>, &mut Window, &mut App) + Send + Sync>;
type OpenStringDialogFn = Arc<dyn Fn(String, &mut Window, &mut App) + Send + Sync>;
type OpenGameDialogFn = Arc<dyn Fn(&GameId, &mut Window, &mut App) + Send + Sync>;

/// Hooks installed by the shell bridging `feature-library` and `feature-import-dialogs`.
#[derive(Clone, Default)]
pub struct ImportDialogHooks {
    pub open_add_game: Option<OpenDialogFn>,
    pub open_add_dropped_file: Option<OpenPathDialogFn>,
    pub open_edit_app: Option<OpenStringDialogFn>,
    pub open_play_as_pc_game: Option<OpenGameDialogFn>,
    pub open_metadata_fetch: Option<OpenGameDialogFn>,
    pub open_add_folder: Option<OpenDialogFn>,
    pub open_add_dropped_folder: Option<OpenFolderDialogFn>,
    pub open_add_dropped_files: Option<OpenPathsDialogFn>,
    pub embed_art_picker: Option<EmbedArtPickerFn>,
    pub embed_metadata_fetcher: Option<EmbedMetadataFetcherFn>,
}

impl Global for ImportDialogHooks {}

pub fn install(hooks: ImportDialogHooks, cx: &mut App) {
    cx.set_global(hooks);
}

fn hooks(cx: &App) -> Option<ImportDialogHooks> {
    cx.try_global::<ImportDialogHooks>().cloned()
}

pub fn open_add_game_dialog(window: &mut Window, cx: &mut App) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_add_game) {
        f(window, cx);
    }
}

pub fn open_add_dropped_file_dialog(path: PathBuf, window: &mut Window, cx: &mut App) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_add_dropped_file) {
        f(path, window, cx);
    }
}

pub fn open_edit_app_dialog(app_name: String, window: &mut Window, cx: &mut App) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_edit_app) {
        f(app_name, window, cx);
    }
}

pub fn open_play_as_pc_game_dialog(id: &GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_play_as_pc_game) {
        f(id, window, cx);
    }
}

pub fn open_metadata_fetch_dialog(id: &GameId, window: &mut Window, cx: &mut App) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_metadata_fetch) {
        f(id, window, cx);
    }
}

pub fn open_add_folder_dialog(window: &mut Window, cx: &mut App) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_add_folder) {
        f(window, cx);
    }
}

pub fn open_add_dropped_folder_dialog(path: PathBuf, window: &mut Window, cx: &mut App) {
    open_rom_folder_dialog(path, None, window, cx);
}

/// Keep the selected console when importing a ROM folder.
pub fn open_rom_folder_dialog(
    path: PathBuf,
    system: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_add_dropped_folder) {
        f(path, system, window, cx);
    }
}

pub fn open_add_dropped_files_dialog(paths: Vec<PathBuf>, window: &mut Window, cx: &mut App) {
    if let Some(f) = hooks(cx).and_then(|h| h.open_add_dropped_files) {
        f(paths, window, cx);
    }
}

pub fn embed_art_picker(
    req: ArtPickerRequest,
    on_done: ArtPickerDoneFn,
    window: &mut Window,
    cx: &mut App,
) -> Option<(SharedString, AnyView)> {
    let f = hooks(cx).and_then(|h| h.embed_art_picker)?;
    Some(f(req, on_done, window, cx))
}

pub fn embed_metadata_fetcher(
    mode: FetcherMode,
    query: String,
    existing: ExistingMetadata,
    on_done: MetadataFetchDoneFn,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyView> {
    let f = hooks(cx).and_then(|h| h.embed_metadata_fetcher)?;
    Some(f(mode, query, existing, on_done, window, cx))
}

/// Turn `iroriLaunchBox` on and download the LaunchBox box-art index now.
pub fn turn_on_and_download_launchbox(cx: &mut App) -> Option<BackendTask<Result<()>>> {
    let store = store_ports::emulation_port(cx)?;
    let b = backend(cx);
    Some(crate::run(cx, async move {
        b.settings.update_app(|s| s.launchbox = true);
        store.download_launchbox().await
    }))
}
