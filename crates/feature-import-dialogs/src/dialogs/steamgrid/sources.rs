//! Art kinds, artwork sources, image normalizers, and pure grid cursor helpers
//! for the online Art Picker dialog.

use gpui_kit::SharedString;
use irori_extras::gamedb::GameDbGame;
use irori_extras::igdb::{IgdbGame, ImageSize, image_url};
use irori_extras::lutris::LutrisGame;
use irori_extras::steamgrid::{ImageFilter, SgdbGame, SgdbImage};
use irori_extras::vndb::VndbNovel;
use irori_extras::wiki::SteamArtMatch;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::LaunchBoxGame;

pub use irori_ui::import_dialogs::{ArtKind, ArtSource};

/// Filter for static vs animated SteamGridDB artwork in [`super::ArtPicker`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ArtAnimationFilter {
    #[default]
    All,
    Static,
    Animated,
}

impl ArtAnimationFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Static, Self::Animated];

    pub fn sgdb_types(self) -> Vec<String> {
        match self {
            Self::All => vec!["static".into(), "animated".into()],
            Self::Static => vec!["static".into()],
            Self::Animated => vec!["animated".into()],
        }
    }

    pub fn matches(self, found: &Found) -> bool {
        let animated = found.source == ArtSource::SteamGridDb && found.image.is_animated();
        match self {
            Self::All => true,
            Self::Static => !animated,
            Self::Animated => animated,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Static => "static",
            Self::Animated => "animated",
        }
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Self::All => "library.art.filter_all",
            Self::Static => "library.art.filter_static",
            Self::Animated => "library.art.filter_animated",
        })
    }
}

pub(crate) trait ArtKindExt {
    fn filter(self) -> ImageFilter;
    fn none_found(self, game: &str) -> SharedString;
    fn title(self) -> SharedString;
    fn thumb_rem(self) -> (f32, f32);
}

impl ArtKindExt for ArtKind {
    /// Listing filter for this kind.
    fn filter(self) -> ImageFilter {
        let dimensions: &[&str] = match self {
            ArtKind::Cover => &["600x900", "342x482", "660x930"],
            ArtKind::Square => &["512x512", "1024x1024"],
            ArtKind::Wide => &["460x215", "920x430"],
            ArtKind::Background | ArtKind::Logo | ArtKind::Icon => &[],
        };
        ImageFilter {
            dimensions: dimensions.iter().map(|d| (*d).to_owned()).collect(),
            styles: Vec::new(),
            types: Vec::new(),
        }
    }

    /// "No covers found for “Hades”."
    fn none_found(self, game: &str) -> SharedString {
        t_args(
            match self {
                ArtKind::Cover => "library.art.none_found.cover",
                ArtKind::Square => "library.art.none_found.square",
                ArtKind::Wide => "library.art.none_found.wide",
                ArtKind::Background => "library.art.none_found.background",
                ArtKind::Logo => "library.art.none_found.logo",
                ArtKind::Icon => "library.art.none_found.icon",
            },
            &[("name", game)],
        )
    }

    /// Dialog title while picking.
    fn title(self) -> SharedString {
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
            ArtKind::Square | ArtKind::Icon => (6.0, 6.0),
            ArtKind::Wide => (10.0, 4.67),
            ArtKind::Background => (12.5, 4.0),
            ArtKind::Logo => (9.0, 4.0),
        }
    }
}

pub(crate) fn art_kind_title(kind: ArtKind) -> SharedString {
    kind.title()
}

pub(crate) trait ArtSourceExt {
    fn name(self) -> SharedString;
    fn slug(self) -> &'static str;
}

impl ArtSourceExt for ArtSource {
    /// The source's name, which is never translated.
    fn name(self) -> SharedString {
        match self {
            ArtSource::All => t("library.art.source_all"),
            ArtSource::Steam => "Steam".into(),
            ArtSource::GameDb => t("library.art.source.gamedb"),
            ArtSource::SteamGridDb => "SteamGridDB".into(),
            ArtSource::Igdb => "IGDB".into(),
            ArtSource::LaunchBox => irori_extras::launchbox::SOURCE_NAME.into(),
            ArtSource::Lutris => t("library.art.source.lutris"),
            ArtSource::Vndb => "VNDB".into(),
            ArtSource::ScreenScraper => "ScreenScraper".into(),
            ArtSource::Web => t("library.art.source_web"),
        }
    }

    /// Stable element-id and debug-selector slug (`art-source-{slug}`, `art-filter-{slug}`).
    fn slug(self) -> &'static str {
        match self {
            ArtSource::All => "all",
            ArtSource::Steam => "steam",
            ArtSource::GameDb => "gamedb",
            ArtSource::SteamGridDb => "sgdb",
            ArtSource::Igdb => "igdb",
            ArtSource::LaunchBox => "launchbox",
            ArtSource::Lutris => "lutris",
            ArtSource::Vndb => "vndb",
            ArtSource::ScreenScraper => "screenscraper",
            ArtSource::Web => "web",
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
    const HINTS: &[&str] = &[
        "cover",
        "box art",
        "boxart",
        "banner",
        "header",
        "wallpaper",
        "hero",
        "logo",
        "icon",
    ];
    if HINTS.iter().any(|word| lower.contains(word)) {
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
        None => q.to_owned(),
    }
}

fn sized_image(id: u64, url: &str, width: u32, height: u32) -> SgdbImage {
    SgdbImage {
        id,
        url: url.to_owned(),
        thumb: url.to_owned(),
        width: Some(width),
        height: Some(height),
        mime: None,
    }
}

/// Steam's public CDN images of `m` for `kind`: cover (600×900), wide header
/// (460×215), hero + header backgrounds, logo, and community icon.
pub fn steam_images(kind: ArtKind, m: &SteamArtMatch) -> Vec<SgdbImage> {
    match kind {
        ArtKind::Cover => vec![sized_image(m.app_id, &m.cover_url, 600, 900)],
        ArtKind::Wide => vec![sized_image(m.app_id, &m.header_url, 460, 215)],
        ArtKind::Background => vec![
            sized_image(m.app_id, &m.hero_url, 1920, 620),
            sized_image(m.app_id, &m.header_url, 460, 215),
        ],
        ArtKind::Logo => m
            .logo_url
            .as_deref()
            .map(|u| vec![sized_image(m.app_id, u, 800, 300)])
            .unwrap_or_default(),
        ArtKind::Icon => m
            .icon_url
            .as_deref()
            .map(|u| vec![sized_image(m.app_id, u, 184, 184)])
            .unwrap_or_default(),
        ArtKind::Square => Vec::new(),
    }
}

/// A LaunchBox game's pictures for `kind`: boxes for covers, Clear Logo for
/// logos, and fanart for backgrounds.
pub fn launchbox_images(kind: ArtKind, game: &LaunchBoxGame) -> Vec<(Found, SharedString)> {
    let make = |url: String| Found {
        source: ArtSource::LaunchBox,
        image: SgdbImage {
            id: u64::from(game.id),
            thumb: url.clone(),
            url,
            width: None,
            height: None,
            mime: None,
        },
    };
    match kind {
        ArtKind::Cover => game
            .boxes
            .iter()
            .map(|art| {
                let caption = match (&art.region, art.reconstructed) {
                    (Some(region), false) => region.clone().into(),
                    (Some(region), true) => {
                        t_args("library.art.launchbox.reconstructed", &[("region", region)])
                    }
                    (None, false) => t("library.art.launchbox.no_region"),
                    (None, true) => t("library.art.launchbox.reconstructed_no_region"),
                };
                (make(art.url()), caption)
            })
            .collect(),
        ArtKind::Logo => {
            if !game.logos.is_empty() {
                game.logos
                    .iter()
                    .map(|art| {
                        let caption = art
                            .region
                            .clone()
                            .map(SharedString::from)
                            .unwrap_or_else(|| t("library.art.launchbox.clear_logo"));
                        (make(art.url()), caption)
                    })
                    .collect()
            } else {
                game.logo_url()
                    .into_iter()
                    .map(|url| (make(url), t("library.art.launchbox.clear_logo")))
                    .collect()
            }
        }
        ArtKind::Background => game
            .fanart_url()
            .into_iter()
            .map(|url| (make(url), t("library.art.launchbox.fanart")))
            .collect(),
        ArtKind::Square | ArtKind::Wide | ArtKind::Icon => Vec::new(),
    }
}

/// LizardByte GameDB images of `game` for `kind`: cover or artworks/screenshots.
pub fn gamedb_images(kind: ArtKind, game: &GameDbGame) -> Vec<SgdbImage> {
    let img = |url: &str| SgdbImage {
        id: game.id,
        url: url.to_owned(),
        thumb: url.to_owned(),
        width: None,
        height: None,
        mime: None,
    };
    match kind {
        ArtKind::Cover => game
            .cover_url(ImageSize::CoverBig)
            .into_iter()
            .map(|u| img(&u))
            .collect(),
        ArtKind::Background => game
            .artworks
            .iter()
            .chain(&game.screenshots)
            .filter_map(|id| image_url(id, ImageSize::FullHD))
            .map(|u| img(&u))
            .collect(),
        ArtKind::Square | ArtKind::Wide | ArtKind::Logo | ArtKind::Icon => Vec::new(),
    }
}

/// Lutris images of `game` for `kind`: cover or background.
pub fn lutris_images(kind: ArtKind, id: u64, game: &LutrisGame) -> Vec<SgdbImage> {
    let img = |url: &str| SgdbImage {
        id,
        url: url.to_owned(),
        thumb: url.to_owned(),
        width: None,
        height: None,
        mime: None,
    };
    match kind {
        ArtKind::Cover => game.cover_url.iter().map(|u| img(u)).collect(),
        ArtKind::Background => game.background_url.iter().map(|u| img(u)).collect(),
        ArtKind::Square | ArtKind::Wide | ArtKind::Logo | ArtKind::Icon => Vec::new(),
    }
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
        mime: None,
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
#[cfg(test)]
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
            mime: None,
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
        (None, _) => items.first().copied().unwrap_or(*current),
        (Some(i), _) if forward => items.get((i + 1) % n).copied().unwrap_or(*current),
        (Some(i), _) => items.get((i + n - 1) % n).copied().unwrap_or(*current),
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
