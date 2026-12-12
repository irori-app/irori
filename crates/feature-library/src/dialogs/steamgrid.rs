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
use irori_emulation::LaunchBoxStatus;
use irori_emulation::launchbox::LaunchBoxGame;
use irori_extras::igdb::{IgdbGame, ImageSize, image_url};
use irori_extras::steamgrid::{self, ApiKey, ImageFilter, SgdbGame, SgdbImage};
use irori_extras::vndb::VndbNovel;
use irori_extras::web_images::{self, WebShape};
use irori_extras::wiki::{self, SteamArtMatch};
use irori_ui::art_picker::{ArtSlot, OnPicked};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

/// Where SteamGridDB users create an API key.
const API_KEY_PAGE: &str = "https://www.steamgriddb.com/profile/preferences/api";
/// Images shown per game; the rest are rarely useful and cost downloads.
const MAX_IMAGES: usize = 60;
/// Pictures whose size is read at once.
const SIZE_READS: usize = 4;

/// Which artwork to pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtKind {
    /// Vertical 2:3 library cover (SteamGridDB "grids").
    Cover,
    /// Square artwork (square "grids").
    Square,
    /// Wide/landscape cover (SteamGridDB horizontal "grids", Steam header).
    Wide,
    /// Wide background (SteamGridDB "heroes").
    Background,
    /// The game's name as artwork, usually transparent (SteamGridDB "logos").
    Logo,
    /// Square icon used for Desktop and Start Menu shortcuts (SteamGridDB "icons").
    Icon,
}

impl ArtKind {
    /// Listing filter for this kind.
    pub fn filter(self) -> ImageFilter {
        let dimensions: &[&str] = match self {
            ArtKind::Cover => &["600x900", "342x482", "660x930"],
            ArtKind::Square => &["512x512", "1024x1024"],
            ArtKind::Wide => &["460x215", "920x430"],
            ArtKind::Background | ArtKind::Logo | ArtKind::Icon => &[],
        };
        ImageFilter {
            dimensions: dimensions.iter().map(|d| d.to_string()).collect(),
            styles: Vec::new(),
        }
    }

    /// "No covers found for “Hades”."
    pub fn none_found(self, game: &str) -> SharedString {
        let key = match self {
            ArtKind::Cover => "library.art.none_found.cover",
            ArtKind::Square => "library.art.none_found.square",
            ArtKind::Wide => "library.art.none_found.wide",
            ArtKind::Background => "library.art.none_found.background",
            ArtKind::Logo => "library.art.none_found.logo",
            ArtKind::Icon => "library.art.none_found.icon",
        };
        t_args(key, &[("name", game)])
    }

    /// Dialog title while picking.
    pub fn title(self) -> SharedString {
        t(match self {
            ArtKind::Cover => "library.art.title.cover",
            ArtKind::Square => "library.art.title.square",
            ArtKind::Wide => "library.art.title.wide",
            ArtKind::Background => "library.art.title.background",
            ArtKind::Logo => "library.art.title.logo",
            ArtKind::Icon => "library.art.title.icon",
        })
    }

    /// Thumbnail width and height, in rem.
    fn thumb_rem(self) -> (f32, f32) {
        match self {
            ArtKind::Cover => (6.0, 9.0),
            ArtKind::Square => (6.0, 6.0),
            ArtKind::Wide => (10.0, 4.67),
            ArtKind::Background => (12.5, 4.0),
            ArtKind::Logo => (9.0, 4.0),
            ArtKind::Icon => (6.0, 6.0),
        }
    }
}

/// Where the picker searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtSource {
    /// Every source that can be searched, each taking its best match.
    All,
    /// Public Steam Store search + official CDN (free, no API key needed).
    Steam,
    SteamGridDb,
    Igdb,
    /// LaunchBox's box art, for a ROM's cover.
    LaunchBox,
    /// VNDB's visual novels, searched on their own.
    Vndb,
    /// Explicit on-demand web image search (DuckDuckGo -> Bing -> Google).
    Web,
}

impl ArtSource {
    /// The source's name, which is never translated.
    fn name(self) -> SharedString {
        match self {
            ArtSource::All => t("library.art.source_all"),
            ArtSource::Steam => "Steam".into(),
            ArtSource::SteamGridDb => "SteamGridDB".into(),
            ArtSource::Igdb => "IGDB".into(),
            ArtSource::LaunchBox => irori_extras::launchbox::SOURCE_NAME.into(),
            ArtSource::Vndb => "VNDB".into(),
            ArtSource::Web => t("library.art.source_web"),
        }
    }
}

/// Auto-appended Web image style hint when `query` doesn't already name one.
pub(super) fn web_search_suffix(query: &str, kind: ArtKind) -> Option<&'static str> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let lower = q.to_ascii_lowercase();
    let has_hint = [
        "cover",
        "box art",
        "boxart",
        "banner",
        "header",
        "wallpaper",
        "hero",
        "logo",
        "icon",
    ]
    .iter()
    .any(|word| lower.contains(word));
    if has_hint {
        return None;
    }
    Some(match kind {
        ArtKind::Cover | ArtKind::Square => "game cover",
        ArtKind::Wide => "game header banner",
        ArtKind::Background => "wallpaper",
        ArtKind::Logo => "logo",
        ArtKind::Icon => "game icon",
    })
}

/// Build the search query used by the on-demand Web tab, appending a slot
/// keyword unless the user already typed one.
pub fn web_search_query(query: &str, kind: ArtKind) -> String {
    let q = query.trim();
    if q.is_empty() {
        return String::new();
    }
    match web_search_suffix(q, kind) {
        Some(suffix) => format!("\"{q}\" {suffix}"),
        None => q.to_string(),
    }
}

/// Steam's public CDN images of `m` for `kind`: cover (600×900), wide header
/// (460×215), or hero + header backgrounds. Steam doesn't supply square grids or logos here.
pub fn steam_images(kind: ArtKind, m: &SteamArtMatch) -> Vec<SgdbImage> {
    match kind {
        ArtKind::Cover => vec![SgdbImage {
            id: m.app_id,
            url: m.cover_url.clone(),
            thumb: m.cover_url.clone(),
            width: Some(600),
            height: Some(900),
        }],
        ArtKind::Wide => vec![SgdbImage {
            id: m.app_id,
            url: m.header_url.clone(),
            thumb: m.header_url.clone(),
            width: Some(460),
            height: Some(215),
        }],
        ArtKind::Background => vec![
            SgdbImage {
                id: m.app_id,
                url: m.hero_url.clone(),
                thumb: m.hero_url.clone(),
                width: Some(1920),
                height: Some(620),
            },
            SgdbImage {
                id: m.app_id,
                url: m.header_url.clone(),
                thumb: m.header_url.clone(),
                width: Some(460),
                height: Some(215),
            },
        ],
        ArtKind::Square | ArtKind::Logo | ArtKind::Icon => Vec::new(),
    }
}

/// A LaunchBox game's boxes as pictures, with each one's caption (its
/// region, as LaunchBox names it).
pub fn launchbox_images(game: &LaunchBoxGame) -> Vec<(Found, SharedString)> {
    game.boxes
        .iter()
        .map(|art| {
            let url = art.url();
            let found = Found {
                source: ArtSource::LaunchBox,
                image: SgdbImage {
                    id: u64::from(game.id),
                    thumb: url.clone(),
                    url,
                    width: None,
                    height: None,
                },
            };
            let caption = match (&art.region, art.reconstructed) {
                (Some(region), false) => region.clone().into(),
                (Some(region), true) => {
                    t_args("library.art.launchbox.reconstructed", &[("region", region)])
                }
                (None, false) => t("library.art.launchbox.no_region"),
                (None, true) => t("library.art.launchbox.reconstructed_no_region"),
            };
            (found, caption)
        })
        .collect()
}

/// VNDB's images of `novel` for `kind`: its cover, or its screenshots as
/// backgrounds (both already only those flagged safe). VNDB has no square
/// art or logos.
pub fn vndb_images(kind: ArtKind, novel: &VndbNovel) -> Vec<SgdbImage> {
    let id = novel.number().unwrap_or_default();
    let image = |i: &irori_extras::vndb::VndbImage| SgdbImage {
        id,
        url: i.url.clone(),
        thumb: i.thumbnail.clone(),
        width: None,
        height: None,
    };
    match kind {
        ArtKind::Cover => novel.cover.iter().map(image).collect(),
        ArtKind::Background => novel.screenshots.iter().map(image).collect(),
        ArtKind::Square | ArtKind::Wide | ArtKind::Logo | ArtKind::Icon => Vec::new(),
    }
}

/// A picture found, with where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub source: ArtSource,
    pub image: SgdbImage,
}

/// The game a search result means without asking: the one named like the
/// search once folded, else the first.
pub fn pick_game<'a>(games: &'a [SgdbGame], query: &str) -> Option<&'a SgdbGame> {
    let wanted = irori_services::search::fold(query);
    games
        .iter()
        .find(|g| irori_services::search::fold(&g.name) == wanted)
        .or(games.first())
}

/// How many of `found` each source holds, in the order they first appear;
/// empty when they all come from one, where filtering would show nothing new.
pub fn source_counts(found: &[Found]) -> Vec<(ArtSource, usize)> {
    let mut counts: Vec<(ArtSource, usize)> = Vec::new();
    for f in found {
        match counts.iter_mut().find(|(s, _)| *s == f.source) {
            Some((_, n)) => *n += 1,
            None => counts.push((f.source, 1)),
        }
    }
    if counts.len() < 2 {
        counts.clear();
    }
    counts
}

/// The pictures of `found` the source filter shows (`None` for all).
pub fn shown(found: &[Found], filter: Option<ArtSource>) -> impl Iterator<Item = &Found> {
    found
        .iter()
        .filter(move |f| filter.is_none_or(|s| s == f.source))
}

/// IGDB's images of `game` for `kind`: its cover, or its artworks then
/// screenshots as backgrounds. IGDB has no square art or logos.
pub fn igdb_images(kind: ArtKind, game: &IgdbGame) -> Vec<SgdbImage> {
    let image = |id: &str, thumb: ImageSize, full: ImageSize| {
        Some(SgdbImage {
            id: game.id,
            url: image_url(id, full)?,
            thumb: image_url(id, thumb)?,
            width: None,
            height: None,
        })
    };
    match kind {
        ArtKind::Cover => game
            .cover
            .iter()
            .filter_map(|id| image(id, ImageSize::CoverBig, ImageSize::Original))
            .collect(),
        ArtKind::Background => game
            .artworks
            .iter()
            .chain(&game.screenshots)
            .filter_map(|id| image(id, ImageSize::ScreenshotMed, ImageSize::FullHD))
            .collect(),
        ArtKind::Square | ArtKind::Wide | ArtKind::Logo | ArtKind::Icon => Vec::new(),
    }
}

/// Key context of the picker, where the arrows move between pictures.
pub const ART_PICKER_CONTEXT: &str = "ArtPicker";

/// A direction the picker's cursor moves in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    Left,
    Right,
}

/// Where the cursor goes from `cursor` in `len` pictures laid out `columns`
/// to a row: `Some` picture, or `None` to leave the pictures for the search
/// field above (up from the first row). With no cursor yet, any step but up
/// lands on the first picture.
pub fn step_cursor(cursor: Option<usize>, len: usize, columns: usize, step: Step) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let columns = columns.max(1);
    let Some(at) = cursor.map(|c| c.min(len - 1)) else {
        return (step != Step::Up).then_some(0);
    };
    match step {
        Step::Left => Some(at.saturating_sub(1)),
        Step::Right => Some((at + 1).min(len - 1)),
        Step::Up => at.checked_sub(columns),
        // The last row may be short: land on its last picture.
        Step::Down if at / columns == (len - 1) / columns => Some(at),
        Step::Down => Some((at + columns).min(len - 1)),
    }
}

/// The item after (or before) `current` in `items`, wrapping around; the
/// first when `current` isn't one of them.
pub fn cycle<T: PartialEq + Copy>(items: &[T], current: &T, forward: bool) -> T {
    let at = items.iter().position(|i| i == current);
    let n = items.len();
    match (at, n) {
        (_, 0) => *current,
        (None, _) => items[0],
        (Some(i), _) if forward => items[(i + 1) % n],
        (Some(i), _) => items[(i + n - 1) % n],
    }
}

/// What to do after a search returned `games`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchOutcome {
    NoMatch,
    /// Exactly one match: show its images right away.
    Single(SgdbGame),
    Choose(Vec<SgdbGame>),
}

pub fn search_outcome(mut games: Vec<SgdbGame>) -> SearchOutcome {
    match games.len() {
        0 => SearchOutcome::NoMatch,
        1 => SearchOutcome::Single(games.remove(0)),
        _ => SearchOutcome::Choose(games),
    }
}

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
                        this.phase = Phase::Idle;
                        if !this.query.read(cx).value().trim().is_empty() {
                            this.search(cx);
                            return;
                        }
                    } else if this.key.is_none() && this.source == ArtSource::SteamGridDb {
                        this._task = None;
                        this.phase = Phase::NoKey;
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
        self.phase = Phase::Images("Test".into(), found);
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
            self.phase = Phase::NoKey;
            cx.notify();
        } else {
            self.phase = Phase::Idle;
            self.search(cx);
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let key = match self.source {
            ArtSource::All => return self.search_all(cx),
            ArtSource::Steam => return self.search_steam(cx),
            ArtSource::SteamGridDb => match self.key.clone() {
                Some(key) => Some(key),
                None => return,
            },
            ArtSource::Igdb => None,
            ArtSource::LaunchBox => return self.search_launchbox(cx),
            ArtSource::Vndb => return self.search_vndb(cx),
            ArtSource::Web => return self.search_web(cx),
        };
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.phase = Phase::Searching;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            match key {
                Some(key) => Ok((steamgrid::search_games(&key, &query).await?, Vec::new())),
                None => {
                    let found = b.search_igdb(&query).await?;
                    let games = found
                        .iter()
                        .map(|g| SgdbGame {
                            id: g.id,
                            name: g.name.clone(),
                            release_date: None,
                        })
                        .collect();
                    Ok((games, found))
                }
            }
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let result = result.map(|(games, found)| {
                    this.igdb_found = found;
                    games
                });
                match result.map(search_outcome) {
                    Ok(SearchOutcome::NoMatch) => {
                        this.games.clear();
                        this.phase = Phase::Message(t("library.art.no_games"));
                    }
                    Ok(SearchOutcome::Single(game)) => {
                        this.games = vec![game.clone()];
                        this.load_images(game, cx);
                    }
                    Ok(SearchOutcome::Choose(games)) => {
                        this.games = games;
                        this.phase = Phase::Games;
                    }
                    Err(e) => this.phase = Phase::Message(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search Steam's public store search (zero API key).
    fn search_steam(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.phase = Phase::Searching;
        cx.notify();
        let language = irori_ui::i18n::language();
        let linked = self.linked_steam_app.filter(|_| query == self.first_title);
        let task = irori_ui::run(cx, async move {
            if let Some(app_id) = linked {
                let art = wiki::resolve_steam_artwork_in(app_id, &language).await;
                let mut record = SteamArtMatch::from_app(app_id, art.name.unwrap_or(query));
                record.cover_url = art.cover_url;
                record.hero_url = art.hero_url;
                record.header_url = art.header_url;
                return Ok(vec![record]);
            }
            wiki::search_steam_artwork_in(&query, &language).await
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let result = result.map(|found| {
                    let games = found
                        .iter()
                        .map(|m| SgdbGame {
                            id: m.app_id,
                            name: m.name.clone(),
                            release_date: None,
                        })
                        .collect::<Vec<_>>();
                    this.steam_found = found;
                    games
                });
                match result.map(search_outcome) {
                    Ok(SearchOutcome::NoMatch) => {
                        this.games.clear();
                        this.phase = Phase::Message(t("library.art.no_games"));
                    }
                    Ok(SearchOutcome::Single(game)) => {
                        this.games = vec![game.clone()];
                        this.load_images(game, cx);
                    }
                    Ok(SearchOutcome::Choose(games)) => {
                        this.games = games;
                        this.phase = Phase::Games;
                    }
                    Err(e) => this.phase = Phase::Message(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search web images directly (DuckDuckGo -> Bing -> Google), only when
    /// explicitly opened on or switched to the "Web" tab.
    fn search_web(&mut self, cx: &mut Context<Self>) {
        let raw_query = self.query.read(cx).value().trim().to_string();
        if raw_query.is_empty() {
            return;
        }
        let kind = self.kind;
        let query = web_search_query(&raw_query, kind);
        let (transparent, shape) = match kind {
            ArtKind::Cover => (false, None),
            ArtKind::Square => (false, Some(WebShape::Square)),
            ArtKind::Wide | ArtKind::Background => (false, Some(WebShape::Wide)),
            ArtKind::Logo => (true, None),
            ArtKind::Icon => (true, Some(WebShape::Square)),
        };
        self.filter = None;
        self.cursor = None;
        self.phase = Phase::Searching;
        cx.notify();
        let label: SharedString = raw_query.into();
        let task = irori_ui::run(cx, async move {
            web_images::search(&query, transparent, shape).await
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.phase = match result {
                    Ok(images) if images.is_empty() => Phase::Message(kind.none_found(&label)),
                    Ok(images) => {
                        let found: Vec<Found> = images
                            .into_iter()
                            .take(MAX_IMAGES)
                            .enumerate()
                            .map(|(ix, img)| Found {
                                source: ArtSource::Web,
                                image: SgdbImage {
                                    id: ix as u64,
                                    url: img.image_url,
                                    thumb: img.thumb_url,
                                    width: (img.width > 0).then_some(img.width),
                                    height: (img.height > 0).then_some(img.height),
                                },
                            })
                            .collect();
                        Phase::Images(label, found)
                    }
                    Err(_) => Phase::Message(t("library.art.web_failed")),
                };
                this.read_sizes(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search VNDB alone; its novels already hold their images.
    fn search_vndb(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.phase = Phase::Searching;
        cx.notify();
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.search_vndb(&query).await });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let result = result.map(|found| {
                    let games = found
                        .iter()
                        .filter_map(|n| {
                            Some(SgdbGame {
                                id: n.number()?,
                                name: n.title.clone(),
                                release_date: None,
                            })
                        })
                        .collect::<Vec<_>>();
                    this.vndb_found = found;
                    games
                });
                match result.map(search_outcome) {
                    Ok(SearchOutcome::NoMatch) => {
                        this.games.clear();
                        this.phase = Phase::Message(t("library.art.no_games"));
                    }
                    Ok(SearchOutcome::Single(game)) => {
                        this.games = vec![game.clone()];
                        this.load_images(game, cx);
                    }
                    Ok(SearchOutcome::Choose(games)) => {
                        this.games = games;
                        this.phase = Phase::Games;
                    }
                    Err(e) => this.phase = Phase::Message(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Search every source at once: each takes the game its search means
    /// ([`pick_game`]; a ROM's own LaunchBox match for its title), and their
    /// pictures show together, LaunchBox's boxes first. A source that fails
    /// leaves the others' pictures; only all failing says why.
    fn search_all(&mut self, cx: &mut Context<Self>) {
        let searchable = self.searchable();
        if searchable.len() < 2 {
            return;
        }
        let query = self.query.read(cx).value().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.games.clear();
        self.steam_found.clear();
        self.igdb_found.clear();
        self.launchbox_found.clear();
        self.phase = Phase::Searching;
        cx.notify();
        let (b, kind) = (backend(cx), self.kind);
        let (key, steam_on, igdb_on) = (self.key.clone(), self.steam_on, self.igdb_on);
        // LaunchBox takes part once its game list is here; its pill offers
        // the download otherwise.
        let launchbox = self
            .rom
            .clone()
            .zip(crate::emulation_store(cx))
            .filter(|(_, store)| store.launchbox_status() == LaunchBoxStatus::Ready);
        let own = launchbox
            .as_ref()
            .filter(|_| query == self.first_title)
            .and_then(|(app, store)| store.launchbox_game(app));
        let attempted = searchable
            .iter()
            .filter(|s| **s != ArtSource::LaunchBox || launchbox.is_some())
            .count();
        let language = irori_ui::i18n::language();
        let linked = self.linked_steam_app.filter(|_| query == self.first_title);
        let task = irori_ui::run(cx, async move {
            let steam = async {
                if !steam_on {
                    return anyhow::Ok(None);
                }
                let mut record = if let Some(app_id) = linked {
                    SteamArtMatch::from_app(app_id, query.clone())
                } else {
                    let matches = wiki::search_steam_artwork_in(&query, &language).await?;
                    let games: Vec<SgdbGame> = matches
                        .iter()
                        .map(|m| SgdbGame {
                            id: m.app_id,
                            name: m.name.clone(),
                            release_date: None,
                        })
                        .collect();
                    let Some(picked) = pick_game(&games, &query) else {
                        return anyhow::Ok(None);
                    };
                    let Some(record) = matches.into_iter().find(|m| m.app_id == picked.id) else {
                        return anyhow::Ok(None);
                    };
                    record
                };
                let art = wiki::resolve_steam_artwork_in(record.app_id, &language).await;
                if let Some(name) = art.name {
                    record.name = name;
                }
                record.cover_url = art.cover_url;
                record.hero_url = art.hero_url;
                record.header_url = art.header_url;
                let found = steam_images(kind, &record)
                    .into_iter()
                    .map(|image| Found {
                        source: ArtSource::Steam,
                        image,
                    })
                    .collect::<Vec<_>>();
                Ok(Some((record.name, found, Vec::new())))
            };
            let sgdb = async {
                let Some(key) = key else {
                    return anyhow::Ok(None);
                };
                let games = steamgrid::search_games(&key, &query).await?;
                let Some(game) = pick_game(&games, &query).cloned() else {
                    return anyhow::Ok(None);
                };
                let filter = kind.filter();
                let images = match kind {
                    ArtKind::Background => steamgrid::heroes(&key, game.id, &filter).await?,
                    ArtKind::Logo => steamgrid::logos(&key, game.id, &filter).await?,
                    ArtKind::Icon => steamgrid::icons(&key, game.id, &filter).await?,
                    ArtKind::Cover | ArtKind::Square | ArtKind::Wide => {
                        steamgrid::grids(&key, game.id, &filter).await?
                    }
                };
                let found = images
                    .into_iter()
                    .take(MAX_IMAGES)
                    .map(|image| Found {
                        source: ArtSource::SteamGridDb,
                        image,
                    })
                    .collect::<Vec<_>>();
                Ok(Some((game.name, found, Vec::new())))
            };
            let igdb = async {
                if !igdb_on {
                    return anyhow::Ok(None);
                }
                let found = b.search_igdb(&query).await?;
                let games: Vec<SgdbGame> = found
                    .iter()
                    .map(|g| SgdbGame {
                        id: g.id,
                        name: g.name.clone(),
                        release_date: None,
                    })
                    .collect();
                let Some(game) = pick_game(&games, &query) else {
                    return anyhow::Ok(None);
                };
                let record = found.iter().find(|g| g.id == game.id);
                Ok(record.map(|g| {
                    let found = igdb_images(kind, g)
                        .into_iter()
                        .take(MAX_IMAGES)
                        .map(|image| Found {
                            source: ArtSource::Igdb,
                            image,
                        })
                        .collect::<Vec<_>>();
                    (g.name.clone(), found, Vec::new())
                }))
            };
            let boxes = async {
                let game = match (own, launchbox) {
                    (Some(own), _) => Some(own),
                    (None, Some((app, store))) => {
                        let games = store.search_launchbox(&app, &query).await?;
                        let named: Vec<SgdbGame> = games
                            .iter()
                            .map(|g| SgdbGame {
                                id: u64::from(g.id),
                                name: g.name.clone(),
                                release_date: None,
                            })
                            .collect();
                        pick_game(&named, &query)
                            .and_then(|p| games.iter().find(|g| u64::from(g.id) == p.id))
                            .cloned()
                    }
                    _ => None,
                };
                Ok(game.map(|g| {
                    let (found, captions): (Vec<_>, Vec<_>) =
                        launchbox_images(&g).into_iter().unzip();
                    (g.name, found, captions)
                }))
            };
            let (boxes, sgdb, steam, igdb) = futures::join!(boxes, sgdb, steam, igdb);
            Ok([boxes, sgdb, steam, igdb].map(|answer| answer.map_err(|e| format!("{e:#}"))))
        });
        let query: SharedString = self.query.read(cx).value().trim().to_string().into();
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.phase = match result {
                    Ok(answers) => {
                        let mut found = Vec::new();
                        let mut name = None;
                        let mut errors = Vec::new();
                        for answer in answers {
                            match answer {
                                Ok(Some((game, images, captions))) => {
                                    name.get_or_insert(game);
                                    for (f, c) in images.iter().zip(captions) {
                                        this.captions.insert(f.image.url.clone(), c);
                                    }
                                    found.extend(images);
                                }
                                Ok(None) => {}
                                Err(e) => errors.push(e),
                            }
                        }
                        if !found.is_empty() {
                            Phase::Images(name.map(Into::into).unwrap_or(query), found)
                        } else if errors.len() == attempted {
                            Phase::Message(errors.join("\n").into())
                        } else {
                            Phase::Message(kind.none_found(&query))
                        }
                    }
                    Err(e) => Phase::Message(format!("{e:#}").into()),
                };
                this.read_sizes(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Show the boxes of the game the ROM library matched, or search the
    /// system's LaunchBox games for what the user typed.
    fn search_launchbox(&mut self, cx: &mut Context<Self>) {
        let (Some(store), Some(app)) = (crate::emulation_store(cx), self.rom.clone()) else {
            return;
        };
        match store.launchbox_status() {
            LaunchBoxStatus::Missing => {
                self.phase = Phase::NoLaunchBox;
                cx.notify();
                return;
            }
            // A download already runs: wait for it, then search.
            LaunchBoxStatus::Downloading => return self.download_launchbox(cx),
            LaunchBoxStatus::Ready => {}
        }
        let query = self.query.read(cx).value().trim().to_string();
        let own = (query.is_empty() || query == self.first_title)
            .then(|| store.launchbox_game(&app))
            .flatten();
        if query.is_empty() && own.is_none() {
            self.phase = Phase::Idle;
            cx.notify();
            return;
        }
        self.filter = None;
        self.cursor = None;
        self.phase = Phase::Searching;
        cx.notify();
        // The ROM's own match goes straight to its boxes; anything else the
        // user typed searches the system's games.
        let task = irori_ui::run(cx, async move {
            match own {
                Some(own) => Ok(vec![own]),
                None => store.search_launchbox(&app, &query).await,
            }
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(found) => {
                        let games: Vec<SgdbGame> = found
                            .iter()
                            .map(|g| SgdbGame {
                                id: u64::from(g.id),
                                name: g.name.clone(),
                                release_date: None,
                            })
                            .collect();
                        this.launchbox_found = found;
                        match search_outcome(games) {
                            SearchOutcome::NoMatch => {
                                this.games.clear();
                                this.phase = Phase::Message(t("library.art.no_games"));
                            }
                            SearchOutcome::Single(game) => {
                                this.games = vec![game.clone()];
                                this.load_images(game, cx);
                            }
                            SearchOutcome::Choose(games) => {
                                this.games = games;
                                this.phase = Phase::Games;
                            }
                        }
                    }
                    Err(e) => this.phase = Phase::Message(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Download LaunchBox's game list (the user asked, which turns
    /// `iroriLaunchBox` on, as the text above the button says), then show
    /// the boxes.
    pub(crate) fn download_launchbox(&mut self, cx: &mut Context<Self>) {
        let Some(task) = crate::launchbox::turn_on_and_download(cx) else {
            return;
        };
        self.phase = Phase::Downloading;
        cx.notify();
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.phase = Phase::Idle;
                        this.search(cx);
                    }
                    Err(e) => this.phase = Phase::Message(format!("{e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Note the sizes the shown pictures' sources gave, and read the others'
    /// from their first bytes, a few at a time, off the UI thread.
    fn read_sizes(&mut self, cx: &mut Context<Self>) {
        let Phase::Images(_, found) = &self.phase else {
            return;
        };
        let mut unknown = Vec::new();
        for f in found {
            match f.image.size() {
                Some(size) => {
                    self.sizes.insert(f.image.url.clone(), size);
                }
                None if !self.sizes.contains_key(&f.image.url) => unknown.push(f.image.url.clone()),
                None => {}
            }
        }
        if unknown.is_empty() {
            return;
        }
        let task = irori_ui::run(cx, async move {
            use futures::StreamExt as _;
            let sizes: Vec<(String, (u32, u32))> = futures::stream::iter(unknown)
                .map(|url| async move {
                    let size = irori_extras::image_size::fetch(&url).await;
                    size.ok().flatten().map(|s| (url, s))
                })
                .buffer_unordered(SIZE_READS)
                .filter_map(|s| async move { s })
                .collect()
                .await;
            Ok(sizes)
        });
        self._sizes_task = Some(cx.spawn(async move |this, cx| {
            let Ok(sizes) = task.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.sizes.extend(sizes);
                cx.notify();
            })
            .ok();
        }));
    }

    fn load_images(&mut self, game: SgdbGame, cx: &mut Context<Self>) {
        self.cursor = None;
        let name: SharedString = game.name.clone().into();
        if self.source == ArtSource::LaunchBox {
            let boxes = self
                .launchbox_found
                .iter()
                .find(|g| u64::from(g.id) == game.id)
                .map(launchbox_images)
                .unwrap_or_default();
            let mut found = Vec::with_capacity(boxes.len());
            for (f, caption) in boxes {
                self.captions.insert(f.image.url.clone(), caption);
                found.push(f);
            }
            self.phase = if found.is_empty() {
                Phase::Message(self.kind.none_found(&name))
            } else {
                Phase::Images(name, found)
            };
            self.read_sizes(cx);
            cx.notify();
            return;
        }
        if self.source == ArtSource::Steam {
            let mut record = self
                .steam_found
                .iter()
                .find(|m| m.app_id == game.id)
                .cloned()
                .unwrap_or_else(|| SteamArtMatch::from_app(game.id, game.name.clone()));
            let kind = self.kind;
            let language = irori_ui::i18n::language();
            self.phase = Phase::Loading(name.clone());
            cx.notify();
            let task = irori_ui::run(cx, async move {
                let art = wiki::resolve_steam_artwork_in(record.app_id, &language).await;
                record.cover_url = art.cover_url;
                record.hero_url = art.hero_url;
                record.header_url = art.header_url;
                Ok(steam_images(kind, &record))
            });
            self._task = Some(cx.spawn(async move |this, cx| {
                let result = task.await;
                this.update(cx, |this, cx| {
                    this.phase = match result {
                        Ok(images) if images.is_empty() => Phase::Message(kind.none_found(&name)),
                        Ok(images) => {
                            let found = images
                                .into_iter()
                                .map(|image| Found {
                                    source: ArtSource::Steam,
                                    image,
                                })
                                .collect();
                            Phase::Images(name, found)
                        }
                        Err(e) => Phase::Message(format!("{e:#}").into()),
                    };
                    this.read_sizes(cx);
                    cx.notify();
                })
                .ok();
            }));
            return;
        }
        if matches!(self.source, ArtSource::Igdb | ArtSource::Vndb) {
            let source = self.source;
            let images = if source == ArtSource::Igdb {
                self.igdb_found
                    .iter()
                    .find(|g| g.id == game.id)
                    .map(|g| igdb_images(self.kind, g))
            } else {
                self.vndb_found
                    .iter()
                    .find(|n| n.number() == Some(game.id))
                    .map(|n| vndb_images(self.kind, n))
            };
            let images: Vec<Found> = images
                .unwrap_or_default()
                .into_iter()
                .map(|image| Found { source, image })
                .collect();
            self.phase = if images.is_empty() {
                Phase::Message(self.kind.none_found(&name))
            } else {
                Phase::Images(name, images)
            };
            self.read_sizes(cx);
            cx.notify();
            return;
        }
        let Some(key) = self.key.clone() else {
            return;
        };
        self.phase = Phase::Loading(name.clone());
        cx.notify();
        let kind = self.kind;
        let task = irori_ui::run(cx, async move {
            let filter = kind.filter();
            match kind {
                ArtKind::Background => steamgrid::heroes(&key, game.id, &filter).await,
                ArtKind::Logo => steamgrid::logos(&key, game.id, &filter).await,
                ArtKind::Icon => steamgrid::icons(&key, game.id, &filter).await,
                ArtKind::Cover | ArtKind::Square | ArtKind::Wide => {
                    steamgrid::grids(&key, game.id, &filter).await
                }
            }
        });
        self._task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.phase = match result {
                    Ok(images) if images.is_empty() => Phase::Message(kind.none_found(&name)),
                    Ok(mut images) => {
                        images.truncate(MAX_IMAGES);
                        let found = images
                            .into_iter()
                            .map(|image| Found {
                                source: ArtSource::SteamGridDb,
                                image,
                            })
                            .collect();
                        Phase::Images(name, found)
                    }
                    Err(e) => Phase::Message(format!("{e:#}").into()),
                };
                this.read_sizes(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// The pictures shown, the source filter applied.
    fn shown_count(&self) -> usize {
        match &self.phase {
            Phase::Images(_, found) => shown(found, self.filter).count(),
            _ => 0,
        }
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
            (Phase::Images(_, found), Some(ix)) if self.focus.is_focused(window) => {
                shown(found, self.filter)
                    .nth(ix)
                    .map(|f| f.image.url.clone())
            }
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
                self.filter = cycle(&filters, &self.filter, forward);
                self.cursor = None;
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
        self.phase = if self.games.len() > 1 {
            Phase::Games
        } else {
            Phase::Idle
        };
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
                            this.phase = Phase::Idle;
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

mod parts;
mod render;
#[cfg(test)]
use parts::ellipsize_caption;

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
