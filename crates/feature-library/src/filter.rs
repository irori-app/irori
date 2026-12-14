//! Library view criteria, their persistence, and the cached filtered list.
//!
//! [`ViewFilter`] is what the toolbar and the Filters popover edit. It maps onto
//! [`irori_services::LibraryFilter`] for the heavy lifting and adds what the
//! service filter cannot express (several categories of both kinds at once,
//! an "Uncategorized" choice, play statuses, hiding games whose files are
//! missing). The result
//! is cached by library revision, user-data identity, category-index
//! identity, update-set identity, availability identity and filter, so
//! rendering never refilters an unchanged library. Grouping (by play status,
//! game mode, genre, category, or a game's facts in [`crate::groups`])
//! reorders that result into sections ([`StatusGroup`]) in the same pass.
//!
//! Saved views and the persisted view keep criteria this version doesn't
//! know ([`ViewFilter::unknown`]), so a view a newer Irori saved keeps its
//! filters when an older one rewrites the file.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{GameId, GameInfo, GameMode, InstallPlatform, Paths, Runner, json_store};
use irori_services::{
    AchievementIndex, AchievementStatus, CategoryIndex, CategoryRef, EffectiveStatus,
    LibraryFilter, LibrarySnapshot, LibrarySort, ScoreProvider, StoreFilter, UserData,
};
use irori_ui::i18n::{t, t_args};
use serde::{Deserialize, Serialize};

use crate::groups;

/// Which install states to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallFilter {
    #[default]
    Any,
    Installed,
    NotInstalled,
}

/// Extract the 4-digit release year from a `"YYYY-MM-DD…"` date string.
pub fn release_year_of(date: &str) -> Option<i32> {
    date.get(..4)?.parse::<i32>().ok()
}

/// Distinct release years present in `library`, newest first.
pub fn present_release_years(library: &LibrarySnapshot) -> Vec<i32> {
    let mut years: BTreeSet<i32> = library
        .games
        .iter()
        .filter_map(|g| library.release_date(g).and_then(release_year_of))
        .collect();
    let mut out: Vec<i32> = std::mem::take(&mut years).into_iter().collect();
    out.reverse();
    out
}

/// When the shown games came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseWindow {
    #[default]
    Any,
    ThisYear,
    /// This year and the four before it.
    LastFiveYears,
    /// Before the last five years.
    Older,
}

impl ReleaseWindow {
    /// Whether a game released on `date` (`YYYY-MM-DD…`) falls in the window
    /// in `year`. Games with no known date only match [`ReleaseWindow::Any`].
    pub fn contains(self, date: Option<&str>, year: i32) -> bool {
        let released = date.and_then(release_year_of);
        match (self, released) {
            (ReleaseWindow::Any, _) => true,
            (_, None) => false,
            (ReleaseWindow::ThisYear, Some(y)) => y == year,
            (ReleaseWindow::LastFiveYears, Some(y)) => (year - 4..=year).contains(&y),
            (ReleaseWindow::Older, Some(y)) => y < year - 4,
        }
    }

    pub fn label(self) -> String {
        t(match self {
            ReleaseWindow::Any => "library.filters.released.any",
            ReleaseWindow::ThisYear => "library.filters.released.this_year",
            ReleaseWindow::LastFiveYears => "library.filters.released.last_five_years",
            ReleaseWindow::Older => "library.filters.released.older",
        })
        .to_string()
    }
}

/// How the shown games are split into sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grouping {
    /// One list in the chosen order.
    #[default]
    None,
    /// A section per play status, in [`GROUP_ORDER`]; the chosen order holds
    /// within each.
    Status,
    /// A section per game mode, in [`MODE_GROUP_ORDER`]: each game in the
    /// section of its most specific mode ([`mode_section`]).
    Mode,
    /// A section per genre, alphabetically: each game in the section of its
    /// first genre, games without one last.
    Genre,
    /// A section per category of either kind, pinned ones first, then by
    /// name: each game in the section of its first category, games in none
    /// last ([`crate::categories::group_by_category`]).
    Category,
    /// A section per store, in the store switcher's order.
    Store,
    /// A section per platform: the build installed, else the one that
    /// would be installed here ([`crate::groups::platform_section`]).
    Platform,
    /// A section per developer by name, games whose store names none last.
    Developer,
    /// A section per publisher, as [`Grouping::Developer`].
    Publisher,
    /// A section per release year, newest first.
    Year,
    /// Sections of playtime ([`crate::groups::PlaytimeBand`]), most played
    /// first.
    Playtime,
    /// Sections of size on disk ([`crate::groups::SizeBand`]), largest
    /// first, games not installed last.
    Size,
}

impl Grouping {
    /// Every grouping, in the order the Group by menu offers them.
    pub const ALL: [Grouping; 12] = [
        Grouping::None,
        Grouping::Status,
        Grouping::Mode,
        Grouping::Genre,
        Grouping::Category,
        Grouping::Store,
        Grouping::Platform,
        Grouping::Developer,
        Grouping::Publisher,
        Grouping::Year,
        Grouping::Playtime,
        Grouping::Size,
    ];

    /// The groupings by a game's facts that the command palette offers by
    /// name ([`Grouping::palette_label`]); the others have rows of their
    /// own there.
    pub const BY_FACT: [Grouping; 7] = [
        Grouping::Store,
        Grouping::Platform,
        Grouping::Developer,
        Grouping::Publisher,
        Grouping::Year,
        Grouping::Playtime,
        Grouping::Size,
    ];

    /// The Group by menu's name for it.
    pub fn label(self) -> String {
        t(match self {
            Grouping::None => "library.toolbar.group.none",
            Grouping::Status => "library.toolbar.group.status",
            Grouping::Mode => "library.toolbar.group.mode",
            Grouping::Genre => "library.toolbar.group.genre",
            Grouping::Category => "library.toolbar.group.category",
            Grouping::Store => "library.toolbar.group.store",
            Grouping::Platform => "library.toolbar.group.platform",
            Grouping::Developer => "library.toolbar.group.developer",
            Grouping::Publisher => "library.toolbar.group.publisher",
            Grouping::Year => "library.toolbar.group.year",
            Grouping::Playtime => "library.toolbar.group.playtime",
            Grouping::Size => "library.toolbar.group.size",
        })
        .to_string()
    }

    /// The command palette's row for grouping by it: "Group the library by
    /// store", or "Stop grouping the library" while it groups by it.
    /// `None` for the groupings that have rows of their own.
    pub fn palette_label(self, current: Grouping) -> Option<String> {
        if !Grouping::BY_FACT.contains(&self) {
            return None;
        }
        if current == self {
            return Some(t("library.group.palette.stop").to_string());
        }
        let key = match self {
            Grouping::Store => "library.group.palette.store",
            Grouping::Platform => "library.group.palette.platform",
            Grouping::Developer => "library.group.palette.developer",
            Grouping::Publisher => "library.group.palette.publisher",
            Grouping::Year => "library.group.palette.year",
            Grouping::Playtime => "library.group.palette.playtime",
            _ => "library.group.palette.size",
        };
        Some(t(key).to_string())
    }
}

/// Order of the game-mode sections: playing together on one screen first,
/// then co-op, network play and MMOs, single player only, and games whose
/// modes nobody knows (`None`) last.
pub const MODE_GROUP_ORDER: [Option<GameMode>; 6] = [
    Some(GameMode::Local),
    Some(GameMode::Coop),
    Some(GameMode::Online),
    Some(GameMode::Mmo),
    Some(GameMode::Single),
    None,
];

/// The section a game with `modes` goes in when grouped by game mode. A
/// game plays several ways, but sits in one section, so the list keeps each
/// game once: an MMO is an MMO before it is online, a split-screen game is
/// couch play before co-op, co-op is named before network play, and single
/// player is what's left.
pub fn mode_section(modes: &[GameMode]) -> Option<GameMode> {
    [
        GameMode::Mmo,
        GameMode::Local,
        GameMode::Coop,
        GameMode::Online,
        GameMode::Single,
    ]
    .into_iter()
    .find(|m| modes.contains(m))
}

/// Order of the play-status sections: what to pick up next first (games
/// being played, paused, planned), then the rest of the backlog, finished
/// and dropped games last. Stats charts use their own order
/// ([`EffectiveStatus::ALL`]).
pub const GROUP_ORDER: [EffectiveStatus; 7] = [
    EffectiveStatus::Playing,
    EffectiveStatus::OnHold,
    EffectiveStatus::PlanToPlay,
    EffectiveStatus::Played,
    EffectiveStatus::NotPlayed,
    EffectiveStatus::Beaten,
    EffectiveStatus::Abandoned,
];

/// What a section of a grouped list holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupKind {
    Status(EffectiveStatus),
    /// Games of this [`mode_section`]; `None` for modes unknown.
    Mode(Option<GameMode>),
    /// Games whose first genre is this one (as the library spells it
    /// first); `None` for games without a genre.
    Genre(Option<Arc<str>>),
    /// Games whose first category is this one, with its name; `None` for
    /// games in no category.
    Category(Option<(CategoryRef, Arc<str>)>),
    Store(Runner),
    Platform(InstallPlatform),
    /// Games of this developer or publisher (as the library spells it
    /// first); `None` for games whose store names none.
    Company(Company, Option<Arc<str>>),
    /// Games released this year; `None` for games of no known date.
    Year(Option<i32>),
    Playtime(crate::groups::PlaytimeBand),
    Size(crate::groups::SizeBand),
}

/// How genres compare: stores spell the same one differently ("Action",
/// "action ").
pub fn genre_key(genre: &str) -> String {
    genre.trim().to_lowercase()
}

/// A game's first genre's key, if it has a genre.
fn first_genre(game: &GameInfo) -> Option<String> {
    game.genres
        .iter()
        .map(|g| genre_key(g))
        .find(|k| !k.is_empty())
}

/// Every genre of the library, as (key, the name it is shown with), by name.
/// A genre spelled several ways is shown as the library spells it first.
pub fn present_genres(library: &LibrarySnapshot) -> Vec<(String, String)> {
    let mut genres: Vec<(String, String)> = genre_names(&library.games).into_iter().collect();
    irori_core::util::sort_by_cached_key(&mut genres, |(key, name)| {
        (name.to_lowercase(), key.clone())
    });
    genres
}

#[cfg(test)]
pub const SHOWN_TAGS: usize = 120;

#[cfg(test)]
pub fn present_tags(library: &LibrarySnapshot) -> Vec<(String, String)> {
    let mut counts: std::collections::HashMap<String, (usize, String)> =
        std::collections::HashMap::new();
    let mut per_game: HashSet<String> = HashSet::new();
    for g in &library.games {
        per_game.clear();
        let terms = library
            .store_tags(g)
            .iter()
            .map(AsRef::as_ref)
            .chain(g.genres.iter().map(String::as_str));
        for raw in terms {
            let key = irori_services::search::tag_key(raw);
            if key.is_empty() || !per_game.insert(key.clone()) {
                continue;
            }
            counts
                .entry(key)
                .or_insert_with(|| (0, raw.trim().to_owned()))
                .0 += 1;
        }
    }
    let mut common: Vec<(String, usize, String)> = counts
        .into_iter()
        .map(|(k, (n, name))| (k, n, name))
        .collect();
    irori_core::util::sort_by(&mut common, |a, b| {
        b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0))
    });
    common.truncate(SHOWN_TAGS);
    let mut tags: Vec<(String, String)> =
        common.into_iter().map(|(k, _, name)| (k, name)).collect();
    irori_core::util::sort_by_cached_key(&mut tags, |(key, name)| {
        (name.to_lowercase(), key.clone())
    });
    tags
}

/// Who made or published a game: facets of the Filters popover, and two of
/// the library's groupings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Company {
    Developer,
    Publisher,
}

impl Company {
    /// The game's developer or publisher, when its store names one.
    pub fn of(self, game: &GameInfo) -> Option<&str> {
        match self {
            Company::Developer => game.developer.as_deref(),
            Company::Publisher => game.publisher.as_deref(),
        }
        .map(str::trim)
        .filter(|c| !c.is_empty())
    }
}

/// How company names compare: stores spell one differently ("Valve",
/// "VALVE ").
pub fn company_key(company: &str) -> String {
    company.trim().to_lowercase()
}

/// The first spelling of each genre key among `games`.
fn genre_names(games: &[Arc<GameInfo>]) -> std::collections::HashMap<String, String> {
    let mut names = std::collections::HashMap::new();
    for genre in games.iter().flat_map(|g| g.genres.iter()) {
        let key = genre_key(genre);
        if !key.is_empty() {
            names.entry(key).or_insert_with(|| genre.trim().to_string());
        }
    }
    names
}

/// Reorder `games` into genre sections by name (stable, so the chosen order
/// holds within each), games without a genre last, and return the non-empty
/// sections. A game in several genres sits in its first one's section, so
/// the list keeps each game once.
pub fn group_by_genre(games: &mut [Arc<GameInfo>]) -> Vec<StatusGroup> {
    let names = genre_names(games);
    let shown: std::collections::HashMap<String, Arc<str>> =
        names.into_iter().map(|(k, n)| (k, Arc::from(n))).collect();
    irori_core::util::sort_by_cached_key(games, |g| match first_genre(g) {
        Some(key) => (
            0,
            shown
                .get(&key)
                .map(|n| n.to_lowercase())
                .unwrap_or_default(),
            key,
        ),
        None => (1, String::new(), String::new()),
    });
    sections(games, |g| {
        GroupKind::Genre(first_genre(g).and_then(|k| shown.get(&k).cloned()))
    })
}

/// One section of a grouped list: the games at `range` of the shown list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusGroup {
    pub kind: GroupKind,
    pub range: std::ops::Range<usize>,
}

/// Split `games`, already ordered so equal kinds sit together, into
/// sections.
pub(crate) fn sections(
    games: &[Arc<GameInfo>],
    kind: impl Fn(&GameInfo) -> GroupKind,
) -> Vec<StatusGroup> {
    let mut groups: Vec<StatusGroup> = Vec::new();
    for (ix, game) in games.iter().enumerate() {
        let kind = kind(game);
        match groups.last_mut() {
            Some(group) if group.kind == kind => group.range.end = ix + 1,
            _ => groups.push(StatusGroup {
                kind,
                range: ix..ix + 1,
            }),
        }
    }
    groups
}

/// Reorder `games` into game-mode sections (stable, so the chosen order
/// holds within each) and return the non-empty sections, reading enriched game
/// modes from `library`.
pub fn group_by_mode_in(
    games: &mut [Arc<GameInfo>],
    library: &LibrarySnapshot,
) -> Vec<StatusGroup> {
    let rank = |g: &Arc<GameInfo>| {
        let section = mode_section(library.game_modes(g));
        MODE_GROUP_ORDER
            .iter()
            .position(|s| *s == section)
            .unwrap_or(MODE_GROUP_ORDER.len())
    };
    irori_core::util::sort_by_cached_key(games, rank);
    sections(games, |g| {
        GroupKind::Mode(mode_section(library.game_modes(g)))
    })
}

/// Reorder `games` into play-status sections (stable, so the chosen order
/// holds within each) and return the non-empty sections.
pub fn group_by_status(games: &mut [Arc<GameInfo>], user: &UserData) -> Vec<StatusGroup> {
    let rank = |status: EffectiveStatus| {
        GROUP_ORDER
            .iter()
            .position(|s| *s == status)
            .unwrap_or(GROUP_ORDER.len())
    };
    irori_core::util::sort_by_cached_key(games, |g| rank(user.effective_status(&g.id().key())));
    sections(games, |g| {
        GroupKind::Status(user.effective_status(&g.id().key()))
    })
}

/// How hidden games are treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HiddenMode {
    /// Hidden games are left out (the default).
    #[default]
    Hide,
    /// Hidden games are shown next to the others.
    Show,
    /// Only hidden games are shown (the "Hidden" view).
    Only,
}

/// One selectable entry of the category filter.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryFilter {
    /// Games that belong to no category.
    Uncategorized,
    Named(String),
}

impl CategoryFilter {
    pub fn label(&self) -> String {
        match self {
            CategoryFilter::Uncategorized => t("library.filter.uncategorized").to_string(),
            CategoryFilter::Named(n) => n.clone(),
        }
    }
}

/// Selected categories; empty means every game. Accepts the single-category
/// shape written by earlier versions (`"all"`, `"uncategorized"`,
/// `{"named": …}`).
fn deserialize_categories<'de, D>(d: D) -> Result<BTreeSet<CategoryFilter>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Legacy {
        All,
        Uncategorized,
        Named(String),
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Set(BTreeSet<CategoryFilter>),
        Legacy(Legacy),
    }
    Ok(match Repr::deserialize(d)? {
        Repr::Set(set) => set,
        Repr::Legacy(Legacy::All) => BTreeSet::new(),
        Repr::Legacy(Legacy::Uncategorized) => [CategoryFilter::Uncategorized].into(),
        Repr::Legacy(Legacy::Named(n)) => [CategoryFilter::Named(n)].into(),
    })
}

/// One account of a store, picked in the library's account switcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountFilter {
    pub runner: Runner,
    pub account_id: String,
}

/// Everything that decides which games the library shows and in which order.
/// Persisted between sessions except for the search query.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewFilter {
    #[serde(skip)]
    pub query: String,
    pub store: StoreFilter,
    /// Additional store selections when 2+ stores are picked simultaneously
    /// (`store` stays `StoreFilter::All` in that case for backwards compatibility).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub stores: BTreeSet<Runner>,
    /// Only the games this account owns, while its store is the one shown.
    pub account: Option<AccountFilter>,
    pub platform: Option<InstallPlatform>,
    pub install: InstallFilter,
    pub favourites_only: bool,
    pub hidden: HiddenMode,
    pub offline_only: bool,
    pub hide_third_party: bool,
    pub updates_only: bool,
    /// Hide installed games whose files are missing (unmounted drive,
    /// deleted folder).
    pub hide_unavailable: bool,
    /// Only games with tracked achievements (`total > 0` in the achievement index).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_achievements_only: bool,
    /// Games matching any of these achievement completion statuses; empty shows every game.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub achievement_statuses: BTreeSet<AchievementStatus>,
    /// Games in any of these categories are shown; empty shows every game.
    #[serde(alias = "category", deserialize_with = "deserialize_categories")]
    pub categories: BTreeSet<CategoryFilter>,
    /// Smart categories (by id) whose games are shown too, with those of
    /// `categories`. Written only while one is picked: clearing the choice
    /// leaves no key behind for a deleted category's id to come back from.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub smart_categories: BTreeSet<String>,
    /// Games in any of these categories are left out, whatever else picks
    /// them. A category is picked or left out, never both.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub excluded_categories: BTreeSet<CategoryFilter>,
    /// Smart categories (by id) whose games are left out, as
    /// [`ViewFilter::excluded_categories`].
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub excluded_smart_categories: BTreeSet<String>,
    pub released: ReleaseWindow,
    /// Games released in any of these years; empty shows every game.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub release_years: BTreeSet<i32>,
    /// Emulated games of these systems only (systems catalog ids); empty
    /// shows every game.
    pub systems: BTreeSet<String>,
    /// Local eXo packs (`"eXoDOS"`, `"eXoWin9x"`, etc.); empty shows every game.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub exo_collections: BTreeSet<String>,
    /// Games in any of these play statuses (as stats count them: a game
    /// without one is played or not played); empty shows every game.
    pub statuses: BTreeSet<EffectiveStatus>,
    /// Only games every board's rating allows at this age (see
    /// `passes_age_ratings`); `None` shows every game.
    pub max_age: Option<u8>,
    /// With an age limit, also show games no board rated.
    pub include_unrated: bool,
    /// Games a controller plays at least this well; `None` shows every
    /// game.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "irori_core::controller_support::lenient"
    )]
    pub controller: Option<irori_core::ControllerSupport>,
    /// Games with any of these modes; empty shows every game.
    #[serde(deserialize_with = "deserialize_modes")]
    pub modes: BTreeSet<GameMode>,
    /// Games with any of these genres, as they were shown when picked and
    /// compared by [`genre_key`]; empty shows every game.
    pub genres: BTreeSet<String>,
    /// Games with any of these store tags (Steam's), as shown when picked
    /// and compared by `tag_key`; empty shows every game.
    pub tags: BTreeSet<String>,
    /// Games made by any of these developers, as shown when picked and
    /// compared by [`company_key`]; empty shows every game.
    pub developers: BTreeSet<String>,
    /// Games published by any of these, as [`ViewFilter::developers`].
    pub publishers: BTreeSet<String>,
    #[serde(deserialize_with = "deserialize_sort")]
    pub sort: LibrarySort,
    /// Review score provider used when `sort == LibrarySort::Score`.
    #[serde(default, skip_serializing_if = "ScoreProvider::is_default")]
    pub score_provider: ScoreProvider,
    pub descending: bool,
    /// Sections the list is split into. Like sorting, it orders rather than
    /// narrows, so filter resets keep it.
    #[serde(deserialize_with = "deserialize_grouping")]
    pub group: Grouping,
    /// Criteria a newer Irori saved that this one doesn't know, kept as
    /// they were so rewriting the file doesn't drop them.
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
}

/// Selected game modes; modes this version doesn't know are left out.
fn deserialize_modes<'de, D>(d: D) -> Result<BTreeSet<GameMode>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(irori_core::game_mode::lenient(d)?.into_iter().collect())
}

/// A sort order; one this version doesn't know sorts by title, and the
/// rest of the view still reads.
fn deserialize_sort<'de, D>(d: D) -> Result<LibrarySort, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(crate::views::lenient_sort(d)?.unwrap_or(LibrarySort::Title))
}

/// A grouping; one this version doesn't know shows one list.
fn deserialize_grouping<'de, D>(d: D) -> Result<Grouping, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Known(Grouping),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Repr::deserialize(d)? {
        Repr::Known(g) => g,
        Repr::Other(_) => Grouping::None,
    })
}

impl ViewFilter {
    /// Number of criteria set in the Filters popover (search has its own
    /// visible field and is not counted).
    pub fn active_count(&self) -> usize {
        [
            self.store != StoreFilter::All || !self.stores.is_empty(),
            self.account.is_some(),
            self.platform.is_some(),
            self.install != InstallFilter::Any,
            self.favourites_only,
            self.hidden != HiddenMode::Hide,
            self.offline_only,
            self.hide_third_party,
            self.updates_only,
            self.hide_unavailable,
            self.has_achievements_only,
            !self.achievement_statuses.is_empty(),
            self.has_categories(),
            self.has_excluded_categories(),
            self.released != ReleaseWindow::Any,
            !self.release_years.is_empty(),
            !self.systems.is_empty(),
            !self.exo_collections.is_empty(),
            !self.statuses.is_empty(),
            self.max_age.is_some(),
            !self.modes.is_empty(),
            self.controller.is_some(),
            !self.genres.is_empty(),
            !self.tags.is_empty(),
            !self.developers.is_empty(),
            !self.publishers.is_empty(),
        ]
        .into_iter()
        .filter(|b| *b)
        .count()
    }

    /// Reset the Filters popover criteria to their defaults. Sorting,
    /// grouping and search are kept.
    pub fn reset_filters(&mut self) {
        *self = ViewFilter {
            query: std::mem::take(&mut self.query),
            sort: self.sort,
            score_provider: self.score_provider,
            descending: self.descending,
            group: self.group,
            ..Default::default()
        };
    }

    /// Whether sorting, score provider, direction, or grouping differ from default.
    pub fn has_custom_organize(&self) -> bool {
        self.sort != LibrarySort::default()
            || self.score_provider != ScoreProvider::Default
            || self.descending
            || self.group != Grouping::None
    }

    /// Reset sorting, direction, score provider, and grouping to defaults
    /// while keeping active filters and search text intact.
    pub fn reset_organize(&mut self) {
        self.sort = LibrarySort::default();
        self.score_provider = ScoreProvider::Default;
        self.descending = false;
        self.group = Grouping::None;
    }

    /// Reset everything that narrows the list: search, store and filters.
    pub fn clear_all(&mut self) {
        self.reset_filters();
        self.query.clear();
        self.store = StoreFilter::All;
        self.stores.clear();
        self.account = None;
    }

    /// All currently selected stores (combining single-store `store` and multi-store `stores`).
    pub fn selected_stores(&self) -> BTreeSet<Runner> {
        let mut set = self.stores.clone();
        if let StoreFilter::Store(r) = self.store {
            set.insert(r);
        }
        set
    }

    /// Toggle `runner` in the selected store set while keeping single-store
    /// selections in `self.store` for full backwards compatibility.
    pub fn toggle_store(&mut self, runner: Runner) {
        let mut set = self.selected_stores();
        if !set.remove(&runner) {
            set.insert(runner);
        }
        match set.len() {
            0 => {
                self.store = StoreFilter::All;
                self.stores.clear();
                self.account = None;
            }
            1 => {
                if let Some(&only) = set.iter().next() {
                    if self.account.as_ref().is_some_and(|a| a.runner != only) {
                        self.account = None;
                    }
                    self.store = StoreFilter::Store(only);
                }
                self.stores.clear();
            }
            _ => {
                self.store = StoreFilter::All;
                self.stores = set;
                self.account = None;
            }
        }
    }

    /// Clear all store and account selections.
    pub fn clear_stores(&mut self) {
        self.store = StoreFilter::All;
        self.stores.clear();
        self.account = None;
    }

    /// Whether anything narrows the list.
    pub fn is_narrowed(&self) -> bool {
        !self.query.trim().is_empty()
            || self.store != StoreFilter::All
            || !self.stores.is_empty()
            || self.account.is_some()
            || self.active_count() > 0
    }

    /// The one store the list shows: the switcher's choice, or the only
    /// store offered.
    pub fn shown_store(&self, stores: &[Runner]) -> Option<Runner> {
        match (self.store, stores) {
            (StoreFilter::Store(r), _) if stores.contains(&r) => Some(r),
            (_, [only]) => Some(*only),
            _ => None,
        }
    }

    /// Short descriptions of the active criteria, for the "no results" state.
    /// `user` names the smart categories.
    pub fn describe(&self, user: &UserData) -> Vec<String> {
        let text = |key: &str| t(key).to_string();
        let mut out = Vec::new();
        if !self.query.trim().is_empty() {
            let query = self.query.trim();
            out.push(t_args("library.filter.describe.search", &[("query", query)]).to_string());
        }
        let selected_stores = self.selected_stores();
        if !selected_stores.is_empty() {
            let names: Vec<&str> = selected_stores.iter().map(|r| r.store_name()).collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        if let Some(p) = self.platform {
            out.push(platform_label(p));
        }
        match self.install {
            InstallFilter::Any => {}
            InstallFilter::Installed => out.push(text("library.filter.describe.installed")),
            InstallFilter::NotInstalled => out.push(text("library.filter.describe.not_installed")),
        }
        if self.favourites_only {
            out.push(text("library.filter.describe.favourites"));
        }
        match self.hidden {
            HiddenMode::Hide => {}
            HiddenMode::Show => out.push(text("library.filter.describe.hidden_shown")),
            HiddenMode::Only => out.push(text("library.filter.describe.hidden_only")),
        }
        if self.offline_only {
            out.push(text("library.filter.describe.offline"));
        }
        if self.hide_third_party {
            out.push(text("library.filter.describe.no_third_party"));
        }
        if self.updates_only {
            out.push(text("library.filter.describe.updates"));
        }
        if self.hide_unavailable {
            out.push(text("library.filter.describe.missing_hidden"));
        }
        if self.has_achievements_only {
            out.push(text("library.filters.has_achievements"));
        }
        if !self.achievement_statuses.is_empty() {
            let names: Vec<String> = self
                .achievement_statuses
                .iter()
                .map(|s| achievement_status_label(*s).to_string())
                .collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        if self.released != ReleaseWindow::Any {
            let when = self.released.label();
            out.push(t_args("library.filter.describe.released", &[("when", &when)]).to_string());
        }
        if !self.systems.is_empty() {
            let names: Vec<&str> = self
                .systems
                .iter()
                .map(|id| irori_engines::systems::get(id).map_or(id.as_str(), |s| s.short.as_str()))
                .collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        if !self.exo_collections.is_empty() {
            let names: Vec<&str> = self.exo_collections.iter().map(String::as_str).collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        if !self.release_years.is_empty() {
            let years: Vec<String> = self
                .release_years
                .iter()
                .rev()
                .map(ToString::to_string)
                .collect();
            out.push(years.join(&t("library.filter.list_separator")));
        }
        if !self.statuses.is_empty() {
            let names: Vec<String> = self
                .statuses
                .iter()
                .map(|s| irori_ui::play_status::label(*s).to_string())
                .collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        if let Some(age) = self.max_age {
            let key = if self.include_unrated {
                "library.filter.describe.max_age_unrated"
            } else {
                "library.filter.describe.max_age"
            };
            out.push(t_args(key, &[("age", &age.to_string())]).to_string());
        }
        if !self.modes.is_empty() {
            let names: Vec<String> = self
                .modes
                .iter()
                .map(|m| irori_ui::game_mode::label(*m).to_string())
                .collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        if !self.genres.is_empty() {
            let names: Vec<&str> = self.genres.iter().map(String::as_str).collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        if !self.tags.is_empty() {
            let names: Vec<&str> = self.tags.iter().map(String::as_str).collect();
            out.push(names.join(&t("library.filter.list_separator")));
        }
        for (picked, key) in [
            (&self.developers, "library.filter.describe.developers"),
            (&self.publishers, "library.filter.describe.publishers"),
        ] {
            if !picked.is_empty() {
                let names: Vec<&str> = picked.iter().map(String::as_str).collect();
                let names = names.join(&t("library.filter.list_separator"));
                out.push(t_args(key, &[("names", &names)]).to_string());
            }
        }
        let heading = self.category_heading(user);
        match self.category_names(user).len() {
            0 => {}
            1 => out.push(
                t_args("library.filter.describe.category", &[("name", &heading)]).to_string(),
            ),
            _ => out.push(
                t_args("library.filter.describe.categories", &[("names", &heading)]).to_string(),
            ),
        }
        if let Some(level) = self.controller {
            out.push(controller_label(level).to_string());
        }
        let left_out = self.excluded_names(user);
        if !left_out.is_empty() {
            let names = left_out.join(&t("library.filter.list_separator"));
            out.push(
                t_args(
                    "library.filter.describe.not_in_categories",
                    &[("names", &names)],
                )
                .to_string(),
            );
        }
        out
    }

    /// Add or remove one category from the selection. Picking one that was
    /// left out stops leaving it out.
    pub fn toggle_category(&mut self, category: CategoryFilter) {
        self.excluded_categories.remove(&category);
        if !self.categories.remove(&category) {
            self.categories.insert(category);
        }
    }

    /// Whether any category of either kind is left out.
    pub fn has_excluded_categories(&self) -> bool {
        !self.excluded_categories.is_empty() || !self.excluded_smart_categories.is_empty()
    }

    /// Whether `category` is left out.
    pub fn excludes_category(&self, category: &CategoryRef) -> bool {
        match category {
            CategoryRef::Manual(name) => self
                .excluded_categories
                .contains(&CategoryFilter::Named(name.clone())),
            CategoryRef::Smart(id) => self.excluded_smart_categories.contains(id),
        }
    }

    /// Leave a category of either kind out, or stop leaving it out. Leaving
    /// out a picked category unpicks it.
    pub fn toggle_excluded(&mut self, category: &CategoryRef) {
        match category {
            CategoryRef::Manual(name) => {
                let entry = CategoryFilter::Named(name.clone());
                self.categories.remove(&entry);
                if !self.excluded_categories.remove(&entry) {
                    self.excluded_categories.insert(entry);
                }
            }
            CategoryRef::Smart(id) => {
                self.smart_categories.remove(id);
                if !self.excluded_smart_categories.remove(id) {
                    self.excluded_smart_categories.insert(id.clone());
                }
            }
        }
    }

    /// The names of the categories left out, as [`Self::category_names`].
    pub(crate) fn excluded_names(&self, user: &UserData) -> Vec<String> {
        self.excluded_categories
            .iter()
            .map(CategoryFilter::label)
            .chain(
                self.excluded_smart_categories
                    .iter()
                    .filter_map(|id| Some(user.smart_categories.get(id)?.name.clone())),
            )
            .collect()
    }

    /// Whether any category of either kind is picked.
    pub fn has_categories(&self) -> bool {
        !self.categories.is_empty() || !self.smart_categories.is_empty()
    }

    /// Whether `category` is picked.
    pub fn shows_category(&self, category: &CategoryRef) -> bool {
        match category {
            CategoryRef::Manual(name) => self
                .categories
                .contains(&CategoryFilter::Named(name.clone())),
            CategoryRef::Smart(id) => self.smart_categories.contains(id),
        }
    }

    /// Add or remove a category of either kind from the selection.
    pub fn toggle(&mut self, category: &CategoryRef) {
        match category {
            CategoryRef::Manual(name) => {
                self.toggle_category(CategoryFilter::Named(name.clone()));
            }
            CategoryRef::Smart(id) => {
                self.excluded_smart_categories.remove(id);
                if !self.smart_categories.remove(id) {
                    self.smart_categories.insert(id.clone());
                }
            }
        }
    }

    /// Show `category` alone: the other filters give way, the search,
    /// store, sort and grouping stay.
    pub fn show_only(&mut self, category: &CategoryRef) {
        self.reset_filters();
        self.toggle(category);
    }

    /// Pick no category: every game again.
    pub fn clear_categories(&mut self) {
        self.categories.clear();
        self.smart_categories.clear();
        self.excluded_categories.clear();
        self.excluded_smart_categories.clear();
    }

    /// Drop a deleted smart category from the selection.
    pub fn forget_smart(&mut self, id: &str) {
        self.smart_categories.remove(id);
        self.excluded_smart_categories.remove(id);
    }

    /// Drop smart categories `user` no longer has (deleted here or on
    /// another computer).
    pub fn forget_missing_smart(&mut self, user: &UserData) {
        self.smart_categories
            .retain(|id| user.smart_categories.contains_key(id));
        self.excluded_smart_categories
            .retain(|id| user.smart_categories.contains_key(id));
    }

    /// The names of the picked categories: manual ones (and
    /// "Uncategorized"), then smart ones `user` still has.
    pub(crate) fn category_names(&self, user: &UserData) -> Vec<String> {
        self.categories
            .iter()
            .map(CategoryFilter::label)
            .chain(
                self.smart_categories
                    .iter()
                    .filter_map(|id| Some(user.smart_categories.get(id)?.name.clone())),
            )
            .collect()
    }

    /// Follow a category rename in the selection.
    pub fn rename_category(&mut self, from: &str, to: &str) {
        for set in [&mut self.categories, &mut self.excluded_categories] {
            if set.remove(&CategoryFilter::Named(from.to_string())) {
                set.insert(CategoryFilter::Named(to.to_string()));
            }
        }
    }

    /// Drop a deleted category from the selection. When it was the only one
    /// selected, the library returns to every game.
    pub fn forget_category(&mut self, name: &str) {
        self.categories
            .remove(&CategoryFilter::Named(name.to_string()));
        self.excluded_categories
            .remove(&CategoryFilter::Named(name.to_string()));
    }

    /// Title for the selected categories: the name of a single one, the
    /// names of up to three, else a count.
    pub fn category_heading(&self, user: &UserData) -> String {
        let names = self.category_names(user);
        match names.len() {
            0 => String::new(),
            1..=3 => names.join(&t("library.filter.list_separator")),
            n => t_args(
                "library.filter.category_count",
                &[("count", &n.to_string())],
            )
            .to_string(),
        }
    }

    /// The service filter for these criteria. `stores` are the stores the
    /// store switcher offers; a persisted store that is no longer offered
    /// falls back to all stores.
    pub fn to_library_filter(&self, stores: &[Runner]) -> LibraryFilter {
        let store = match self.store {
            StoreFilter::Store(r) if stores.contains(&r) => StoreFilter::Store(r),
            _ => StoreFilter::All,
        };
        LibraryFilter {
            query: self.query.trim().to_string(),
            store,
            platform: self.platform,
            installed_only: self.install == InstallFilter::Installed,
            not_installed_only: self.install == InstallFilter::NotInstalled,
            favourites_only: self.favourites_only,
            show_hidden: self.hidden == HiddenMode::Show,
            hidden_only: self.hidden == HiddenMode::Only,
            offline_capable_only: self.offline_only,
            hide_third_party: self.hide_third_party,
            category: None,
            updates_only: self.updates_only,
            sort: self.sort,
            score_provider: self.score_provider,
            descending: self.descending,
        }
    }
}

/// Display name of a platform; operating systems keep their own names.
pub fn platform_label(platform: InstallPlatform) -> String {
    match platform {
        InstallPlatform::Browser => t("library.platform.browser").to_string(),
        other => other.label().to_string(),
    }
}

/// Where the view criteria are stored.
pub fn state_file() -> PathBuf {
    Paths::get().state_dir().join("library-view.json")
}

/// Load persisted criteria (defaults when missing or unreadable).
pub fn load() -> ViewFilter {
    json_store::read_or_default(&state_file())
}

/// Persist criteria (the search query is never written).
pub fn save(filter: &ViewFilter) -> anyhow::Result<()> {
    json_store::write(&state_file(), filter)
}

/// Stores the store switcher offers: stores with games in the library, plus
/// stores the user is logged in to, leaving out stores the user hid.
/// Ordered like [`Runner::ALL`].
pub fn offered_stores(
    with_games: &HashSet<Runner>,
    logged_in: &dyn Fn(Runner) -> bool,
) -> Vec<Runner> {
    Runner::ALL
        .into_iter()
        .filter(|r| with_games.contains(r) || (r.has_account() && logged_in(*r)))
        .collect()
}

/// Something worked out from the library once per revision rather than on
/// every frame (the stores it has games of, the systems and genres the
/// Filters popover offers).
#[derive(Debug, Default)]
pub struct PerRevision<T> {
    revision: Option<u64>,
    value: T,
    computes: usize,
}

impl<T> PerRevision<T> {
    pub fn get(&mut self, library: &LibrarySnapshot, f: impl FnOnce(&LibrarySnapshot) -> T) -> &T {
        if self.revision != Some(library.revision) {
            self.value = f(library);
            self.revision = Some(library.revision);
            self.computes += 1;
        }
        &self.value
    }

    /// How many times the value was worked out.
    #[cfg(test)]
    pub fn computes(&self) -> usize {
        self.computes
    }
}

/// The stores the library has games of.
pub fn stores_with_games(library: &LibrarySnapshot) -> HashSet<Runner> {
    library.all_games().map(|g| g.runner()).collect()
}

/// The systems the library has games of, in the systems catalogue's order.
pub fn present_systems(library: &LibrarySnapshot) -> Vec<String> {
    let mut present: Vec<String> = library
        .games
        .iter()
        .filter_map(|g| g.system.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    irori_core::util::sort_by_key(&mut present, |id| {
        irori_engines::systems::all()
            .iter()
            .position(|s| &s.id == id)
            .unwrap_or(usize::MAX)
    });
    present
}

/// Local eXo collections present in the library, ordered by frequency descending then name.
pub fn present_exo_collections(library: &LibrarySnapshot) -> Vec<(String, usize)> {
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for exo in library
        .games
        .iter()
        .filter_map(|g| g.exo_collection.as_ref())
    {
        *counts.entry(exo.clone()).or_insert(0) += 1;
    }
    let mut out: Vec<(String, usize)> = counts.into_iter().collect();
    irori_core::util::sort_by(&mut out, |a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    out
}

/// What a controller filter or fact is called.
pub fn controller_label(level: irori_core::ControllerSupport) -> gpui_kit::SharedString {
    t(match level {
        irori_core::ControllerSupport::Partial => "library.controller.any",
        irori_core::ControllerSupport::Full => "library.controller.full",
    })
}

/// Display label for an [`AchievementStatus`] filter chip or smart rule option.
pub fn achievement_status_label(status: AchievementStatus) -> gpui_kit::SharedString {
    t(match status {
        AchievementStatus::NotStarted => "library.achievements.status.not_started",
        AchievementStatus::InProgress => "library.achievements.status.in_progress",
        AchievementStatus::Perfect => "library.achievements.status.perfect",
        AchievementStatus::Mastered => "library.achievements.status.mastered",
    })
}

/// The age limits the Filters popover offers, after "Any": PEGI's steps,
/// which ESRB's, USK's and the others' ages fall between.
pub const AGE_LIMITS: [u8; 4] = [3, 7, 12, 16];

/// Whether a game passes an age limit: every board that rated it allows
/// `limit`, so the strictest rating decides. A game no board rated (or
/// whose only rating is pending) passes only with `include_unrated`.
fn passes_age_ratings(ratings: &[irori_core::AgeRating], limit: u8, include_unrated: bool) -> bool {
    match irori_core::age_rating::strictest_age(ratings) {
        Some(age) => age <= limit,
        None => include_unrated,
    }
}

/// Whether `key` passes the category selection (union of the selected
/// categories; "Uncategorized" matches games in no manual category).
fn in_categories(selected: &BTreeSet<CategoryFilter>, user: &UserData, key: &str) -> bool {
    selected.iter().any(|c| match c {
        CategoryFilter::Uncategorized => !user.categories.values().any(|set| set.contains(key)),
        CategoryFilter::Named(name) => user.categories.get(name).is_some_and(|s| s.contains(key)),
    })
}

/// [`apply_in`] without smart categories (tests).
#[cfg(test)]
pub fn apply(
    filter: &ViewFilter,
    stores: &[Runner],
    library: &LibrarySnapshot,
    user: &UserData,
    updates: &HashSet<GameId>,
    missing: &HashSet<GameId>,
) -> Vec<Arc<GameInfo>> {
    let none = CategoryIndex::default();
    apply_in(filter, stores, library, user, &none, updates, missing)
}

/// Apply the criteria to a library snapshot. `categories` holds the smart
/// categories' games; `missing` holds installed games whose files were not
/// found.
pub fn apply_in(
    filter: &ViewFilter,
    stores: &[Runner],
    library: &LibrarySnapshot,
    user: &UserData,
    categories: &CategoryIndex,
    updates: &HashSet<GameId>,
    missing: &HashSet<GameId>,
) -> Vec<Arc<GameInfo>> {
    let empty = AchievementIndex::default();
    apply_in_with_achievements(
        filter, stores, library, user, categories, updates, missing, &empty,
    )
}

/// Apply the criteria to a library snapshot, including achievement filters
/// evaluated against `achievements`.
#[allow(clippy::too_many_arguments)]
pub fn apply_in_with_achievements(
    filter: &ViewFilter,
    stores: &[Runner],
    library: &LibrarySnapshot,
    user: &UserData,
    categories: &CategoryIndex,
    updates: &HashSet<GameId>,
    missing: &HashSet<GameId>,
    achievements: &AchievementIndex,
) -> Vec<Arc<GameInfo>> {
    let mut games = filter
        .to_library_filter(stores)
        .apply(library, user, updates);
    if !filter.stores.is_empty() {
        let wanted = filter.selected_stores();
        games.retain(|g| wanted.contains(&g.id().runner));
    }
    // A smart category deleted since it was picked picks nothing.
    let smart: Vec<&String> = filter
        .smart_categories
        .iter()
        .filter(|id| user.smart_categories.contains_key(*id))
        .collect();
    if !filter.categories.is_empty() || !smart.is_empty() {
        games.retain(|g| {
            let id = g.id();
            in_categories(&filter.categories, user, &id.key())
                || smart.iter().any(|s| categories.contains(s, &id))
        });
    }
    let left_out: Vec<&String> = filter
        .excluded_smart_categories
        .iter()
        .filter(|id| user.smart_categories.contains_key(*id))
        .collect();
    if !filter.excluded_categories.is_empty() || !left_out.is_empty() {
        games.retain(|g| {
            let id = g.id();
            !in_categories(&filter.excluded_categories, user, &id.key())
                && !left_out.iter().any(|s| categories.contains(s, &id))
        });
    }
    // `smart:` and `collection:` search terms: in one of the categories each
    // names (the index holds every copy of an entry).
    let parsed_query = irori_services::search::ParsedQuery::new(&filter.query);
    let terms = parsed_query.smart_ids(user);
    if !terms.is_empty() {
        games.retain(|g| {
            let id = g.id();
            terms
                .iter()
                .all(|any| any.iter().any(|s| categories.contains(s, &id)))
        });
    }
    let col_terms = parsed_query.collection_targets(user);
    let exc_col_terms = parsed_query.excluded_collection_targets(user);
    if !col_terms.is_empty() || !exc_col_terms.is_empty() {
        games.retain(|g| {
            let id = g.id();
            let mut copy_keys: Vec<String> =
                library.copies_of(&id).iter().map(GameId::key).collect();
            if copy_keys.is_empty() {
                copy_keys.push(id.key());
            }
            let in_target = |(smart_ids, manual_names): &(Vec<String>, Vec<String>)| {
                smart_ids.iter().any(|s| categories.contains(s, &id))
                    || manual_names.iter().any(|name| {
                        user.categories
                            .get(name)
                            .is_some_and(|set| copy_keys.iter().any(|k| set.contains(k)))
                    })
            };
            col_terms.iter().all(in_target) && !exc_col_terms.iter().any(in_target)
        });
    }
    if let Some(account) = &filter.account
        && filter.shown_store(stores) == Some(account.runner)
        && library.owners.keys().any(|id| id.runner == account.runner)
    {
        games.retain(|g| library.owners(&g.id()).contains(&account.account_id));
    }
    if !filter.systems.is_empty() || !filter.exo_collections.is_empty() {
        games.retain(|g| {
            let sys_ok = !filter.systems.is_empty()
                && g.system
                    .as_ref()
                    .is_some_and(|s| filter.systems.contains(s));
            let exo_ok = !filter.exo_collections.is_empty()
                && g.exo_collection.as_ref().is_some_and(|c| {
                    filter
                        .exo_collections
                        .iter()
                        .any(|w| w.eq_ignore_ascii_case(c))
                });
            sys_ok || exo_ok
        });
    }
    if !filter.statuses.is_empty() {
        games.retain(|g| {
            filter
                .statuses
                .contains(&user.effective_status(&g.id().key()))
        });
    }
    if filter.hide_unavailable && !missing.is_empty() {
        games.retain(|g| !missing.contains(&g.id()));
    }
    if let Some(limit) = filter.max_age {
        games.retain(|g| passes_age_ratings(library.age_ratings(g), limit, filter.include_unrated));
    }
    if !filter.modes.is_empty() {
        games.retain(|g| {
            library
                .game_modes(g)
                .iter()
                .any(|m| filter.modes.contains(m))
        });
    }
    if let Some(level) = filter.controller {
        games.retain(|g| {
            library
                .controller_support(g)
                .is_some_and(|c| c.meets(level))
        });
    }
    if !filter.genres.is_empty() {
        let wanted: HashSet<String> = filter.genres.iter().map(|g| genre_key(g)).collect();
        games.retain(|g| g.genres.iter().any(|x| wanted.contains(&genre_key(x))));
    }
    if !filter.tags.is_empty() {
        use irori_services::search::tag_key;
        let wanted: HashSet<String> = filter.tags.iter().map(|t| tag_key(t)).collect();
        games.retain(|g| {
            library
                .store_tags(g)
                .iter()
                .any(|x| wanted.contains(&tag_key(x)))
                || g.genres.iter().any(|x| wanted.contains(&tag_key(x)))
        });
    }
    for (picked, company) in [
        (&filter.developers, Company::Developer),
        (&filter.publishers, Company::Publisher),
    ] {
        if !picked.is_empty() {
            let wanted: HashSet<String> = picked.iter().map(|c| company_key(c)).collect();
            games.retain(|g| {
                company
                    .of(g)
                    .is_some_and(|c| wanted.contains(&company_key(c)))
            });
        }
    }
    if filter.released != ReleaseWindow::Any {
        let year = chrono::Datelike::year(&chrono::Local::now());
        games.retain(|g| filter.released.contains(library.release_date(g), year));
    }
    if !filter.release_years.is_empty() {
        games.retain(|g| {
            library
                .release_date(g)
                .and_then(release_year_of)
                .is_some_and(|y| filter.release_years.contains(&y))
        });
    }
    if filter.has_achievements_only || !filter.achievement_statuses.is_empty() {
        games.retain(|g| {
            let id = g.id();
            let copies = library.copies_of(&id);
            let check_key = |key: &str| {
                let Some(ga) = achievements.games.get(key) else {
                    return false;
                };
                let has_ok = !filter.has_achievements_only || ga.total > 0;
                let status_ok = filter.achievement_statuses.is_empty()
                    || filter.achievement_statuses.iter().any(|s| s.matches(ga));
                has_ok && status_ok
            };
            if copies.is_empty() {
                check_key(&id.key())
            } else {
                copies.iter().any(|c| check_key(&c.key()))
            }
        });
    }
    games
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    user: usize,
    categories: usize,
    updates: usize,
    missing: usize,
    achievements: usize,
    /// The play history's revision, for sorting by times played.
    plays: u64,
    stores: Vec<Runner>,
    filter: ViewFilter,
}

/// The filtered, sorted game list for one set of inputs, with its
/// play-status sections when grouped and an index from game identity to
/// position (keyboard focus is kept by identity).
#[derive(Default)]
pub struct FilteredGames {
    key: Option<CacheKey>,
    games: Arc<[Arc<GameInfo>]>,
    groups: Arc<[StatusGroup]>,
    positions: HashMap<GameId, usize>,
    recomputes: usize,
}

impl FilteredGames {
    /// [`FilteredGames::get_in`] without smart categories (tests).
    #[cfg(test)]
    pub fn get(
        &mut self,
        filter: &ViewFilter,
        stores: &[Runner],
        library: &LibrarySnapshot,
        user: &Arc<UserData>,
        updates: &Arc<HashSet<GameId>>,
        missing: &Arc<HashSet<GameId>>,
    ) -> Arc<[Arc<GameInfo>]> {
        thread_local! {
            static NONE: Arc<CategoryIndex> = Arc::default();
        }
        let none = NONE.with(Arc::clone);
        self.get_in(filter, stores, library, user, &none, updates, missing)
    }

    /// Current list for these inputs, recomputed only when one changed.
    /// `user`, `categories`, `updates` and `missing` are compared by
    /// identity: a new `Arc` is published for every change.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)] // One input per argument, all compared.
    pub fn get_in(
        &mut self,
        filter: &ViewFilter,
        stores: &[Runner],
        library: &LibrarySnapshot,
        user: &Arc<UserData>,
        categories: &Arc<CategoryIndex>,
        updates: &Arc<HashSet<GameId>>,
        missing: &Arc<HashSet<GameId>>,
    ) -> Arc<[Arc<GameInfo>]> {
        thread_local! {
            static EMPTY_ACH: Arc<AchievementIndex> = Arc::default();
        }
        let empty = EMPTY_ACH.with(Arc::clone);
        self.get_in_with_achievements(
            filter, stores, library, user, categories, updates, missing, &empty,
        )
    }

    /// Current list for these inputs including achievement filters, recomputed
    /// only when one changed.
    #[allow(clippy::too_many_arguments)] // One input per argument, all compared.
    pub fn get_in_with_achievements(
        &mut self,
        filter: &ViewFilter,
        stores: &[Runner],
        library: &LibrarySnapshot,
        user: &Arc<UserData>,
        categories: &Arc<CategoryIndex>,
        updates: &Arc<HashSet<GameId>>,
        missing: &Arc<HashSet<GameId>>,
        achievements: &Arc<AchievementIndex>,
    ) -> Arc<[Arc<GameInfo>]> {
        let key = CacheKey {
            revision: library.revision,
            user: Arc::as_ptr(user) as usize,
            categories: Arc::as_ptr(categories) as usize,
            updates: Arc::as_ptr(updates) as usize,
            missing: Arc::as_ptr(missing) as usize,
            achievements: Arc::as_ptr(achievements) as usize,
            plays: irori_services::sessions::stats().revision,
            stores: stores.to_vec(),
            filter: filter.clone(),
        };
        if self.key.as_ref() != Some(&key) {
            let mut games = apply_in_with_achievements(
                filter,
                stores,
                library,
                user,
                categories,
                updates,
                missing,
                achievements,
            );
            self.groups = match filter.group {
                Grouping::None => Arc::from(Vec::new()),
                Grouping::Status => group_by_status(&mut games, user).into(),
                Grouping::Mode => group_by_mode_in(&mut games, library).into(),
                Grouping::Genre => group_by_genre(&mut games).into(),
                Grouping::Category => {
                    crate::categories::group_by_category(&mut games, user, categories).into()
                }
                Grouping::Store => groups::group_by_store(&mut games).into(),
                Grouping::Platform => {
                    let host = irori_core::HostPlatform::current().native();
                    groups::group_by_platform(&mut games, host).into()
                }
                Grouping::Developer => {
                    groups::group_by_company(&mut games, Company::Developer).into()
                }
                Grouping::Publisher => {
                    groups::group_by_company(&mut games, Company::Publisher).into()
                }
                Grouping::Year => groups::group_by_year_in(&mut games, library).into(),
                Grouping::Playtime => groups::group_by_playtime(&mut games, user).into(),
                Grouping::Size => groups::group_by_size(&mut games).into(),
            };
            let games: Arc<[Arc<GameInfo>]> = games.into();
            self.positions = games.iter().enumerate().map(|(i, g)| (g.id(), i)).collect();
            self.games = games;
            self.key = Some(key);
            self.recomputes += 1;
        }
        self.games.clone()
    }

    /// Sections of the last computed list; empty when it is not grouped.
    pub fn groups(&self) -> Arc<[StatusGroup]> {
        self.groups.clone()
    }

    /// Position of a game in the last computed list.
    pub fn position(&self, id: &GameId) -> Option<usize> {
        self.positions.get(id).copied()
    }

    /// How many times the list was rebuilt.
    #[cfg(test)]
    pub fn recomputes(&self) -> usize {
        self.recomputes
    }
}

#[cfg(test)]
pub(crate) mod tests;
