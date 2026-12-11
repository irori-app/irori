//! Playnite-style "Download metadata" engine shared by `Edit details` and
//! `Add game` (sideload): searches Steam (keyless), IGDB (when enabled), and
//! SteamGridDB (when an API key is configured), then resolves metadata and
//! artwork in parallel for the picked game so the user can preview and apply
//! everything in one step.

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription,
    Task, Window,
};
use irori_extras::igdb::{IgdbGame, ImageSize, image_url};
use irori_extras::steamgrid::{self, ApiKey, SgdbGame};
use irori_extras::wiki;
use irori_services::{Backend, SteamAppMetadata};
use irori_ui::i18n::t;
use irori_ui::{backend, models};

use super::steamgrid::{ArtKind, ArtPicker, pick_game};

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
    /// Sideloaded game (`Add game` / `Edit app`): cover, background, icon + developer, release date, genres.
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
    /// Selected artwork URLs in [`ART_SLOTS`] order.
    pub art: [Option<String>; 6],
}

/// Events emitted by [`MetadataFetcher`] to its host dialog.
#[derive(Debug, Clone)]
pub enum MetadataFetchEvent {
    Applied(Box<FetchedMetadata>),
    /// Open the art picker directly on the Web tab when no store match exists.
    SearchWeb(String),
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchSource {
    All,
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
    pub(crate) source: FetchSource,
    pub(crate) has_sgdb: bool,
    pub(crate) has_igdb: bool,
    pub(crate) searching: bool,
    pub(crate) error: Option<String>,
    pub(crate) candidates: Vec<Candidate>,
    pub(crate) step: FetcherStep,
    pub(crate) field_checks: FieldChecks,
    pub(crate) art_checks: [bool; 6],
    pub(crate) slot_picker: Option<(usize, Entity<ArtPicker>)>,
    pub(crate) slot_picker_sub: Option<Subscription>,
    pub(crate) images: Entity<irori_ui::art::LruImageCache>,
    pub(crate) focus: FocusHandle,
    _task: Option<Task<()>>,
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
        let store = irori_ui::art::art_store(cx);
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe_in(&search, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.run_search(window, cx);
                }
            }),
        ];
        let mut this = Self {
            mode,
            existing,
            search,
            source: FetchSource::All,
            has_sgdb,
            has_igdb,
            searching: false,
            error: None,
            candidates: Vec::new(),
            step: FetcherStep::Search,
            field_checks: FieldChecks::default(),
            art_checks: [false; 6],
            slot_picker: None,
            slot_picker_sub: None,
            images: irori_ui::art::LruImageCache::new(32, cx),
            focus: cx.focus_handle(),
            _task: None,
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

    pub(crate) fn run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query_text(cx);
        if query.is_empty() {
            self.candidates.clear();
            self.error = None;
            self.searching = false;
            cx.notify();
            return;
        }
        self.searching = true;
        self.error = None;
        self.step = FetcherStep::Search;
        cx.notify();

        let source = self.source;
        let b = backend(cx);
        let language = irori_ui::i18n::language();
        let sgdb_key = b.cached_steamgrid_api_key();
        let igdb_on = self.has_igdb;
        let linked_app = self.existing.linked_steam_app;

        let task = irori_ui::run(cx, async move {
            search_candidates(b, query, source, language, sgdb_key, igdb_on, linked_app).await
        });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.searching = false;
                match result {
                    Ok(list) => {
                        this.candidates = list;
                        this.error = None;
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
            art,
        };
        cx.emit(MetadataFetchEvent::Applied(Box::new(payload)));
    }
}

async fn search_candidates(
    b: Backend,
    query: String,
    source: FetchSource,
    language: String,
    sgdb_key: Option<ApiKey>,
    igdb_on: bool,
    linked_app: Option<u32>,
) -> anyhow::Result<Vec<Candidate>> {
    let want_steam = matches!(source, FetchSource::All | FetchSource::Steam);
    let want_igdb = igdb_on && matches!(source, FetchSource::All | FetchSource::Igdb);
    let want_sgdb =
        sgdb_key.is_some() && matches!(source, FetchSource::All | FetchSource::SteamGridDb);

    let steam_fut = async {
        if !want_steam {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        if let Some(id) = query.trim().parse::<u32>().ok().filter(|&n| n > 0) {
            let art = wiki::resolve_steam_artwork_in(u64::from(id), &language).await;
            let title = art.name.unwrap_or_else(|| format!("App {id}"));
            out.push(Candidate {
                source: FetchSource::Steam,
                title,
                year: None,
                subtitle: Some(format!("Steam #{id}")),
                thumb_url: Some(art.cover_url),
                steam_app_id: Some(id),
                igdb_game: None,
                sgdb_id: None,
            });
            return Ok(out);
        }
        let matches = wiki::search_steam_artwork_in(&query, &language).await?;
        for m in matches.into_iter().take(12) {
            if let Ok(app_id) = u32::try_from(m.app_id) {
                out.push(Candidate {
                    source: FetchSource::Steam,
                    title: m.name,
                    year: None,
                    subtitle: Some(format!("Steam #{app_id}")),
                    thumb_url: Some(m.cover_url),
                    steam_app_id: Some(app_id),
                    igdb_game: None,
                    sgdb_id: None,
                });
            }
        }
        if let Some(app_id) = linked_app
            && !out.iter().any(|c| c.steam_app_id == Some(app_id))
        {
            let art = wiki::resolve_steam_artwork_in(u64::from(app_id), &language).await;
            let title = art.name.unwrap_or_else(|| query.clone());
            out.insert(
                0,
                Candidate {
                    source: FetchSource::Steam,
                    title,
                    year: None,
                    subtitle: Some(format!("Steam #{app_id}")),
                    thumb_url: Some(art.cover_url),
                    steam_app_id: Some(app_id),
                    igdb_game: None,
                    sgdb_id: None,
                },
            );
        }
        Ok::<Vec<Candidate>, anyhow::Error>(out)
    };

    let igdb_fut = async {
        if !want_igdb {
            return Ok(Vec::new());
        }
        let games = b.search_igdb(&query).await?;
        Ok::<Vec<Candidate>, anyhow::Error>(
            games
                .into_iter()
                .take(8)
                .map(|g| {
                    let subtitle = (!g.developers.is_empty()).then(|| g.developers.join(", "));
                    let thumb = g.cover_url(ImageSize::CoverBig);
                    let year = g.release_year();
                    let title = g.name.clone();
                    Candidate {
                        source: FetchSource::Igdb,
                        title,
                        year,
                        subtitle,
                        thumb_url: thumb,
                        steam_app_id: None,
                        igdb_game: Some(g),
                        sgdb_id: None,
                    }
                })
                .collect(),
        )
    };

    let sgdb_fut = async {
        if !want_sgdb {
            return Ok(Vec::new());
        }
        let Some(key) = sgdb_key.as_ref() else {
            return Ok(Vec::new());
        };
        let games = steamgrid::search_games(key, &query).await?;
        Ok::<Vec<Candidate>, anyhow::Error>(
            games
                .into_iter()
                .take(8)
                .map(|g| Candidate {
                    source: FetchSource::SteamGridDb,
                    title: g.name,
                    year: None,
                    subtitle: Some(format!("SteamGridDB #{}", g.id)),
                    thumb_url: None,
                    steam_app_id: None,
                    igdb_game: None,
                    sgdb_id: Some(g.id),
                })
                .collect(),
        )
    };

    let (steam_res, igdb_res, sgdb_res) = futures::join!(steam_fut, igdb_fut, sgdb_fut);

    let mut out = Vec::new();
    let mut first_err = None;
    for res in [steam_res, igdb_res, sgdb_res] {
        match res {
            Ok(mut items) => out.append(&mut items),
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if out.is_empty()
        && let Some(e) = first_err
    {
        return Err(e);
    }
    Ok(out)
}

async fn fetch_sgdb_slots(key: &ApiKey, game_id: u64) -> [Option<FetchedArt>; 6] {
    let f_cover = ArtKind::Cover.filter();
    let f_square = ArtKind::Square.filter();
    let f_wide = ArtKind::Wide.filter();
    let f_bg = ArtKind::Background.filter();
    let f_logo = ArtKind::Logo.filter();
    let f_icon = ArtKind::Icon.filter();

    let (cover, square, wide, hero, logo, icon) = futures::join!(
        steamgrid::grids(key, game_id, &f_cover),
        steamgrid::grids(key, game_id, &f_square),
        steamgrid::grids(key, game_id, &f_wide),
        steamgrid::heroes(key, game_id, &f_bg),
        steamgrid::logos(key, game_id, &f_logo),
        steamgrid::icons(key, game_id, &f_icon),
    );
    let pick = |res: anyhow::Result<Vec<steamgrid::SgdbImage>>| {
        res.ok()
            .and_then(|v| v.into_iter().next())
            .map(|img| FetchedArt {
                url: img.url,
                source: "SGDB",
            })
    };
    [
        pick(cover),
        pick(square),
        pick(wide),
        pick(hero),
        pick(logo),
        pick(icon),
    ]
}

async fn resolve_sgdb_by_title(key: Option<&ApiKey>, title: &str) -> [Option<FetchedArt>; 6] {
    let Some(key) = key else {
        return Default::default();
    };
    let Ok(games) = steamgrid::search_games(key, title).await else {
        return Default::default();
    };
    let Some(picked): Option<&SgdbGame> = pick_game(&games, title) else {
        return Default::default();
    };
    fetch_sgdb_slots(key, picked.id).await
}

fn fill_missing_art(target: &mut [Option<FetchedArt>; 6], extra: [Option<FetchedArt>; 6]) {
    for (slot, candidate) in target.iter_mut().zip(extra) {
        if slot.is_none() {
            *slot = candidate;
        }
    }
}

async fn resolve_candidate(
    b: Backend,
    candidate: Candidate,
    language: String,
    sgdb_key: Option<ApiKey>,
) -> anyhow::Result<ResolvedBundle> {
    match candidate.source {
        FetchSource::Steam | FetchSource::All => {
            let app_id = candidate.steam_app_id.unwrap_or(0);
            let (steam_art, steam_meta, sgdb_art) = futures::join!(
                wiki::resolve_steam_artwork_in(u64::from(app_id), &language),
                b.steam_app_metadata(app_id),
                resolve_sgdb_by_title(sgdb_key.as_ref(), &candidate.title),
            );
            let meta: SteamAppMetadata = steam_meta.ok().flatten().unwrap_or_default();
            let title = if !meta.name.is_empty() {
                meta.name
            } else {
                steam_art.name.unwrap_or(candidate.title)
            };
            let year = meta
                .release_date
                .as_deref()
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse().ok());
            let mut art: [Option<FetchedArt>; 6] = [
                Some(FetchedArt {
                    url: steam_art.cover_url,
                    source: "Steam",
                }),
                None,
                Some(FetchedArt {
                    url: steam_art.header_url,
                    source: "Steam",
                }),
                Some(FetchedArt {
                    url: steam_art.hero_url,
                    source: "Steam",
                }),
                None,
                None,
            ];
            fill_missing_art(&mut art, sgdb_art);
            Ok(ResolvedBundle {
                title,
                year,
                developer: meta.developer,
                publisher: meta.publisher,
                genres: meta.genres,
                release_date: meta.release_date,
                steam_app_id: (app_id > 0).then_some(app_id),
                igdb_id: None,
                source_label: format!("Steam #{app_id}"),
                art,
            })
        }
        FetchSource::Igdb => {
            let g = candidate.igdb_game.unwrap_or_default();
            let sgdb_art = resolve_sgdb_by_title(sgdb_key.as_ref(), &g.name).await;
            let cover = g
                .cover_url(ImageSize::Original)
                .or_else(|| g.cover_url(ImageSize::CoverBig))
                .map(|url| FetchedArt {
                    url,
                    source: "IGDB",
                });
            let bg = g
                .artworks
                .first()
                .or_else(|| g.screenshots.first())
                .and_then(|id| image_url(id, ImageSize::HD))
                .map(|url| FetchedArt {
                    url,
                    source: "IGDB",
                });
            let mut art: [Option<FetchedArt>; 6] = [cover, None, None, bg, None, None];
            fill_missing_art(&mut art, sgdb_art);
            let join = |list: &[String]| {
                let clean: Vec<&str> = list
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                (!clean.is_empty()).then(|| clean.join(", "))
            };
            Ok(ResolvedBundle {
                title: g.name.clone(),
                year: g.release_year(),
                developer: join(&g.developers),
                publisher: join(&g.publishers),
                genres: g.genres,
                release_date: g.release_date,
                steam_app_id: None,
                igdb_id: (g.id > 0).then_some(g.id),
                source_label: format!("IGDB #{}", g.id),
                art,
            })
        }
        FetchSource::SteamGridDb => {
            let gid = candidate.sgdb_id.unwrap_or(0);
            let sgdb_fut = async {
                match sgdb_key.as_ref() {
                    Some(key) if gid > 0 => fetch_sgdb_slots(key, gid).await,
                    _ => Default::default(),
                }
            };
            let steam_fut = async {
                let matches = wiki::search_steam_artwork_in(&candidate.title, &language)
                    .await
                    .unwrap_or_default();
                let wanted = irori_services::search::fold(&candidate.title);
                let hit = matches
                    .into_iter()
                    .find(|m| irori_services::search::fold(&m.name) == wanted)?;
                let app_id = u32::try_from(hit.app_id).ok()?;
                b.steam_app_metadata(app_id).await.ok().flatten()
            };
            let (art, steam_meta) = futures::join!(sgdb_fut, steam_fut);
            let (developer, publisher, genres, release_date, steam_app_id, year) = match steam_meta
            {
                Some(m) => {
                    let y = m
                        .release_date
                        .as_deref()
                        .and_then(|d| d.get(..4))
                        .and_then(|s| s.parse().ok());
                    (
                        m.developer,
                        m.publisher,
                        m.genres,
                        m.release_date,
                        Some(m.app_id),
                        y,
                    )
                }
                None => (None, None, Vec::new(), None, None, None),
            };
            Ok(ResolvedBundle {
                title: candidate.title,
                year,
                developer,
                publisher,
                genres,
                release_date,
                steam_app_id,
                igdb_id: None,
                source_label: format!("SteamGridDB #{gid}"),
                art,
            })
        }
    }
}
