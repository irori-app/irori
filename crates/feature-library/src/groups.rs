//! The library's groupings by a game's facts: installation status, store,
//! platform, developer, publisher, release year, playtime and size on disk.
//! Each reorders the filtered list into sections (stable, so the chosen order
//! holds within each) and puts every game in exactly one section, so the list
//! keeps each game once. Pure functions, tested here; the heading names come
//! from [`PlaytimeBand::label`] and [`SizeBand::label`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::{GameId, GameInfo, InstallPlatform, Runner};
use irori_services::{AchievementIndex, UserData};
use irori_ui::i18n::t;
use serde::{Deserialize, Serialize};

use crate::filter::{Company, GroupKind, StatusGroup, company_key, sections};

/// Extra context for prefix-aware library filtering.
pub struct PrefixFilterExtras<'a> {
    pub updates: &'a Arc<HashSet<GameId>>,
    pub missing: &'a Arc<HashSet<GameId>>,
    pub achievements: &'a Arc<AchievementIndex>,
    pub prefixes: Option<&'a Arc<irori_services_prefixes::LibraryPrefixIndex>>,
}

/// How the shown games are split into sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grouping {
    /// One list in the chosen order.
    #[default]
    None,
    /// A section per play status, in `GROUP_ORDER`; the chosen order holds
    /// within each.
    Status,
    /// Two sections: installed games first, then games not installed.
    Installed,
    /// A section per game mode, in `MODE_GROUP_ORDER`: each game in the
    /// section of its most specific mode (`mode_section`).
    Mode,
    /// A section per genre, alphabetically: each game in the section of its
    /// first genre, games without one last.
    Genre,
    /// A section per category of either kind, pinned ones first, then by
    /// name: each game in the section of its first category, games in none
    /// last (`crate::categories::group_by_category`).
    Category,
    /// A section per store, in the store switcher's order.
    Store,
    /// A section per emulated console/system, in the systems catalog's order,
    /// with non-emulated games last.
    System,
    /// A section per platform: the build installed, else the one that
    /// would be installed here ([`platform_section`]).
    Platform,
    /// A section per developer by name, games whose store names none last.
    Developer,
    /// A section per publisher, as [`Grouping::Developer`].
    Publisher,
    /// A section per release year, newest first.
    Year,
    /// Sections of playtime ([`PlaytimeBand`]), most played first.
    Playtime,
    /// Sections of size on disk ([`SizeBand`]), largest first, games not installed last.
    Size,
    /// Sections by Wine/Proton prefix (managed and shared prefixes first,
    /// single-game unmanaged prefixes collapsed into "Own prefix").
    Prefix,
}

impl Grouping {
    /// Every grouping, in the order the Group by menu offers them.
    pub const ALL: [Grouping; 15] = [
        Grouping::None,
        Grouping::Status,
        Grouping::Installed,
        Grouping::Mode,
        Grouping::Genre,
        Grouping::Category,
        Grouping::Store,
        Grouping::System,
        Grouping::Platform,
        Grouping::Developer,
        Grouping::Publisher,
        Grouping::Year,
        Grouping::Playtime,
        Grouping::Size,
        Grouping::Prefix,
    ];

    /// The groupings by a game's facts that the command palette offers by
    /// name ([`Grouping::palette_label`]); the others have rows of their
    /// own there.
    pub const BY_FACT: [Grouping; 10] = [
        Grouping::Installed,
        Grouping::Store,
        Grouping::System,
        Grouping::Platform,
        Grouping::Developer,
        Grouping::Publisher,
        Grouping::Year,
        Grouping::Playtime,
        Grouping::Size,
        Grouping::Prefix,
    ];

    /// The Group by menu's name for it.
    pub fn label(self) -> String {
        t(match self {
            Grouping::None => "library.toolbar.group.none",
            Grouping::Status => "library.toolbar.group.status",
            Grouping::Installed => "library.toolbar.group.installed",
            Grouping::Mode => "library.toolbar.group.mode",
            Grouping::Genre => "library.toolbar.group.genre",
            Grouping::Category => "library.toolbar.group.category",
            Grouping::Store => "library.toolbar.group.store",
            Grouping::System => "library.toolbar.group.system",
            Grouping::Platform => "library.toolbar.group.platform",
            Grouping::Developer => "library.toolbar.group.developer",
            Grouping::Publisher => "library.toolbar.group.publisher",
            Grouping::Year => "library.toolbar.group.year",
            Grouping::Playtime => "library.toolbar.group.playtime",
            Grouping::Size => "library.toolbar.group.size",
            Grouping::Prefix => "library.toolbar.group.prefix",
        })
        .to_string()
    }

    /// The command palette's row for grouping by it: "Group the library by
    /// store", or "Stop grouping the library" while it groups by it.
    /// `None` for the groupings that have rows of their own.
    pub fn palette_label(self, current: Grouping) -> Option<String> {
        let key = match self {
            Grouping::Installed => "library.group.palette.installed",
            Grouping::Store => "library.group.palette.store",
            Grouping::System => "library.group.palette.system",
            Grouping::Platform => "library.group.palette.platform",
            Grouping::Developer => "library.group.palette.developer",
            Grouping::Publisher => "library.group.palette.publisher",
            Grouping::Year => "library.group.palette.year",
            Grouping::Playtime => "library.group.palette.playtime",
            Grouping::Size => "library.group.palette.size",
            Grouping::Prefix => "library.group.palette.prefix",
            Grouping::None
            | Grouping::Status
            | Grouping::Mode
            | Grouping::Genre
            | Grouping::Category => return None,
        };
        if current == self {
            return Some(t("library.group.palette.stop").to_string());
        }
        Some(t(key).to_string())
    }
}

/// How long a game has been played, in the sections of
/// [`crate::filter::Grouping::Playtime`]: most played first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaytimeBand {
    Over100Hours,
    Over50Hours,
    Over10Hours,
    OverAnHour,
    UnderAnHour,
    Never,
}

impl PlaytimeBand {
    /// The band of a game played `minutes` in all.
    pub fn of(minutes: u64) -> Self {
        match minutes {
            0 => Self::Never,
            m if m < 60 => Self::UnderAnHour,
            m if m < 10 * 60 => Self::OverAnHour,
            m if m < 50 * 60 => Self::Over10Hours,
            m if m < 100 * 60 => Self::Over50Hours,
            _ => Self::Over100Hours,
        }
    }

    pub fn label(self) -> String {
        t(match self {
            Self::Over100Hours => "library.group.playtime.over_100",
            Self::Over50Hours => "library.group.playtime.over_50",
            Self::Over10Hours => "library.group.playtime.over_10",
            Self::OverAnHour => "library.group.playtime.over_1",
            Self::UnderAnHour => "library.group.playtime.under_1",
            Self::Never => "library.group.playtime.never",
        })
        .to_string()
    }
}

/// Size on disk, in the sections of [`crate::filter::Grouping::Size`]:
/// largest first, installed games of no known size, then games not
/// installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SizeBand {
    Over100Gib,
    Over50Gib,
    Over10Gib,
    Over1Gib,
    Under1Gib,
    Unknown,
    NotInstalled,
}

const GIB: u64 = 1024 * 1024 * 1024;

impl SizeBand {
    /// The band of `game`: by the size its install records, in GiB as
    /// Irori writes sizes.
    pub fn of(game: &GameInfo) -> Self {
        let Some(install) = game.install.as_ref().filter(|_| game.is_installed) else {
            return Self::NotInstalled;
        };
        match install.install_size_bytes {
            0 => Self::Unknown,
            b if b < GIB => Self::Under1Gib,
            b if b < 10 * GIB => Self::Over1Gib,
            b if b < 50 * GIB => Self::Over10Gib,
            b if b < 100 * GIB => Self::Over50Gib,
            _ => Self::Over100Gib,
        }
    }

    pub fn label(self) -> String {
        t(match self {
            Self::Over100Gib => "library.group.size.over_100",
            Self::Over50Gib => "library.group.size.over_50",
            Self::Over10Gib => "library.group.size.over_10",
            Self::Over1Gib => "library.group.size.over_1",
            Self::Under1Gib => "library.group.size.under_1",
            Self::Unknown => "library.group.size.unknown",
            Self::NotInstalled => "library.group.size.not_installed",
        })
        .to_string()
    }
}

/// Order of the platform sections.
pub const PLATFORM_ORDER: [InstallPlatform; 4] = [
    InstallPlatform::Windows,
    InstallPlatform::Linux,
    InstallPlatform::Mac,
    InstallPlatform::Browser,
];

/// The platform a game is grouped under: the build installed, else the
/// build that would be installed on `host` (its own when offered, else the
/// first offered in [`PLATFORM_ORDER`]). A store that names no platform
/// sells Windows builds; a web game is a browser game.
pub fn platform_section(game: &GameInfo, host: InstallPlatform) -> InstallPlatform {
    if let Some(platform) = game.installed_platform().filter(|_| game.is_installed) {
        return platform;
    }
    if game.browser_url.is_some() {
        return InstallPlatform::Browser;
    }
    if game.platforms.contains(&host) {
        return host;
    }
    PLATFORM_ORDER
        .into_iter()
        .find(|p| game.platforms.contains(p))
        .unwrap_or(InstallPlatform::Windows)
}

/// Sections by installation state: installed games first, then games not
/// installed.
pub(crate) fn group_by_installed(games: &mut [Arc<GameInfo>]) -> Vec<StatusGroup> {
    irori_core::util::sort_by_key(games, |g| !g.is_installed);
    sections(games, |g| GroupKind::Installed(g.is_installed))
}

/// Sections by store, in the store switcher's order.
pub fn group_by_store(games: &mut [Arc<GameInfo>]) -> Vec<StatusGroup> {
    let rank = |g: &Arc<GameInfo>| {
        Runner::ALL
            .iter()
            .position(|r| *r == g.runner())
            .unwrap_or(Runner::ALL.len())
    };
    irori_core::util::sort_by_cached_key(games, rank);
    sections(games, |g| GroupKind::Store(g.runner()))
}

/// Sections by emulated console/system, in the systems catalog's order
/// (`irori_engines::systems::all()`), with unrecognized system IDs sorted
/// alphabetically after catalog systems and non-emulated games last.
pub fn group_by_system(games: &mut [Arc<GameInfo>]) -> Vec<StatusGroup> {
    let catalog_rank: HashMap<&str, usize> = irori_engines::systems::all()
        .iter()
        .enumerate()
        .map(|(ix, s)| (s.id.as_str(), ix))
        .collect();
    let mut ids: HashMap<String, Arc<str>> = HashMap::new();
    for id in games
        .iter()
        .filter_map(|g| g.system.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    {
        ids.entry(id.to_owned()).or_insert_with(|| Arc::from(id));
    }
    irori_core::util::sort_by_cached_key(games, |g| {
        match g.system.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => match catalog_rank.get(id) {
                Some(&rank) => (0u8, rank, String::new()),
                None => (1u8, usize::MAX, id.to_lowercase()),
            },
            None => (2u8, usize::MAX, String::new()),
        }
    });
    sections(games, |g| {
        let key = g
            .system
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|id| ids.get(id).cloned());
        GroupKind::System(key)
    })
}

/// Sections by [`platform_section`], in [`PLATFORM_ORDER`].
pub fn group_by_platform(games: &mut [Arc<GameInfo>], host: InstallPlatform) -> Vec<StatusGroup> {
    let rank = |g: &Arc<GameInfo>| {
        let p = platform_section(g, host);
        PLATFORM_ORDER.iter().position(|o| *o == p).unwrap_or(0)
    };
    irori_core::util::sort_by_cached_key(games, rank);
    sections(games, |g| GroupKind::Platform(platform_section(g, host)))
}

/// Sections by developer or publisher, by name, named as the library
/// spells each first; games whose store names none last.
pub fn group_by_company(games: &mut [Arc<GameInfo>], company: Company) -> Vec<StatusGroup> {
    let mut names: HashMap<String, Arc<str>> = HashMap::new();
    for name in games.iter().filter_map(|g| company.of(g)) {
        names
            .entry(company_key(name))
            .or_insert_with(|| Arc::from(name));
    }
    irori_core::util::sort_by_cached_key(games, |g| match company.of(g).map(company_key) {
        Some(key) => {
            let shown = names
                .get(&key)
                .map(|n| n.to_lowercase())
                .unwrap_or_default();
            (0, shown, key)
        }
        None => (1, String::new(), String::new()),
    });
    sections(games, |g| {
        let name = company
            .of(g)
            .and_then(|n| names.get(&company_key(n)).cloned());
        GroupKind::Company(company, name)
    })
}

/// Sections by release year, newest first, reading enriched release dates from
/// `library`; games of no known date last.
pub fn group_by_year_in(
    games: &mut [Arc<GameInfo>],
    library: &irori_services::LibrarySnapshot,
) -> Vec<StatusGroup> {
    let year_of = |g: &GameInfo| {
        library
            .release_date(g)
            .and_then(|d| d.get(..4)?.parse::<i32>().ok())
    };
    irori_core::util::sort_by_cached_key(games, |g| match year_of(g) {
        Some(year) => (0, std::cmp::Reverse(year)),
        None => (1, std::cmp::Reverse(0)),
    });
    sections(games, |g| GroupKind::Year(year_of(g)))
}

/// Sections by [`PlaytimeBand`], most played first.
pub fn group_by_playtime(games: &mut [Arc<GameInfo>], user: &UserData) -> Vec<StatusGroup> {
    let band = |g: &GameInfo| {
        let minutes = user
            .playtime
            .get(&g.id().key())
            .map_or(0, |r| r.total_minutes);
        PlaytimeBand::of(minutes)
    };
    irori_core::util::sort_by_cached_key(games, |g| band(g));
    sections(games, |g| GroupKind::Playtime(band(g)))
}

/// Sections by [`SizeBand`], largest first.
pub fn group_by_size(games: &mut [Arc<GameInfo>]) -> Vec<StatusGroup> {
    irori_core::util::sort_by_cached_key(games, |g| SizeBand::of(g));
    sections(games, |g| GroupKind::Size(SizeBand::of(g)))
}

#[cfg(test)]
mod tests;
