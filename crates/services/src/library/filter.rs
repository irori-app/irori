//! Filtering, searching, and sorting for [`LibrarySnapshot`].

use std::sync::Arc;

use irori_core::{GameId, GameInfo, InstallPlatform, Runner};
use serde::{Deserialize, Serialize};

use super::{LibrarySnapshot, ScoreProvider};
use crate::search::Query;
use crate::userdata::UserData;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StoreFilter {
    #[default]
    All,
    Store(Runner),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LibrarySort {
    #[default]
    Title,
    LastPlayed,
    Playtime,
    InstallSize,
    /// Installed games first, then by title.
    InstalledFirst,
    /// Newest release first.
    ReleaseDate,
    /// Most recently added to the account first.
    DateAdded,
    /// Highest review score first.
    Score,
    /// Most sessions first.
    TimesPlayed,
    /// The user's highest-rated first.
    Rating,
    /// Latest activity first: the store's own time, else the newer of last
    /// played and the store's date added.
    RecentActivity,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 11] = [
        LibrarySort::Title,
        LibrarySort::RecentActivity,
        LibrarySort::LastPlayed,
        LibrarySort::Playtime,
        LibrarySort::TimesPlayed,
        LibrarySort::Rating,
        LibrarySort::DateAdded,
        LibrarySort::ReleaseDate,
        LibrarySort::Score,
        LibrarySort::InstallSize,
        LibrarySort::InstalledFirst,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LibrarySort::Title => "Title",
            LibrarySort::LastPlayed => "Last played",
            LibrarySort::Playtime => "Playtime",
            LibrarySort::InstallSize => "Size on disk",
            LibrarySort::InstalledFirst => "Installed first",
            LibrarySort::ReleaseDate => "Release date",
            LibrarySort::DateAdded => "Date added",
            LibrarySort::Score => "Score",
            LibrarySort::TimesPlayed => "Times played",
            LibrarySort::Rating => "Your rating",
            LibrarySort::RecentActivity => "Recent activity",
        }
    }
}

/// Library view criteria. Persisted by the UI between sessions.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryFilter {
    pub query: String,
    pub store: StoreFilter,
    pub platform: Option<InstallPlatform>,
    pub installed_only: bool,
    pub not_installed_only: bool,
    pub favourites_only: bool,
    pub show_hidden: bool,
    /// Only hidden games (the "Hidden" view).
    pub hidden_only: bool,
    pub offline_capable_only: bool,
    /// Hide games requiring a third-party launcher (EA app, Ubisoft Connect).
    pub hide_third_party: bool,
    pub category: Option<String>,
    pub updates_only: bool,
    pub sort: LibrarySort,
    #[serde(default, skip_serializing_if = "ScoreProvider::is_default")]
    pub score_provider: ScoreProvider,
    pub descending: bool,
}

impl LibraryFilter {
    /// Apply to a snapshot. `updates` holds keys of games with pending updates.
    pub fn apply(
        &self,
        library: &LibrarySnapshot,
        user: &UserData,
        updates: &std::collections::HashSet<GameId>,
    ) -> Vec<Arc<GameInfo>> {
        self.apply_with(library, user, updates, &crate::sessions::stats())
    }

    /// [`LibraryFilter::apply`] counting plays from `plays`.
    pub(crate) fn apply_with(
        &self,
        library: &LibrarySnapshot,
        user: &UserData,
        updates: &std::collections::HashSet<GameId>,
        plays: &crate::sessions::SessionStats,
    ) -> Vec<Arc<GameInfo>> {
        let category = self.category.as_ref().and_then(|c| user.categories.get(c));
        let parsed = crate::search::ParsedQuery::new(&self.query);
        let resolved_categories = parsed.resolve_categories(user);
        let query = Query::new(&parsed.text);
        let index = query.as_ref().map(|_| library.search());
        let mut scored: Vec<(i64, Arc<GameInfo>)> = if query.is_some() {
            Vec::with_capacity(library.games.len().min(64))
        } else {
            Vec::new()
        };
        let mut games: Vec<Arc<GameInfo>> = if query.is_none() {
            Vec::with_capacity(library.games.len())
        } else {
            Vec::new()
        };
        let has_copy_groups = library.has_copy_groups();
        for (ix, g) in library.games.iter().enumerate() {
            // Shown by store, an entry is that store's copy.
            let g = match &self.store {
                StoreFilter::Store(r) if g.runner_ref() != r => {
                    if !has_copy_groups {
                        continue;
                    }
                    match library.copy_on(&g.id(), r) {
                        Some(copy) => copy,
                        None => continue,
                    }
                }
                _ => g,
            };
            let key = g.key_str();
            let hidden = user.hidden.contains(key.as_str());
            if hidden && library.hidden_locked {
                continue;
            }
            if self.hidden_only {
                if !hidden {
                    continue;
                }
            } else if hidden && !self.show_hidden {
                continue;
            }
            if let StoreFilter::Store(r) = &self.store
                && g.runner_ref() != r
            {
                continue;
            }
            if let Some(p) = self.platform {
                let matches = match g.installed_platform() {
                    Some(installed) => installed == p,
                    None => {
                        g.platforms.contains(&p)
                            || (g.platforms.is_empty() && p == InstallPlatform::Windows)
                    }
                };
                if !matches {
                    continue;
                }
            }
            if self.installed_only && !g.is_installed {
                continue;
            }
            if self.not_installed_only && g.is_installed {
                continue;
            }
            if self.favourites_only && !user.favourites.contains(key.as_str()) {
                continue;
            }
            if self.offline_capable_only && !g.can_run_offline {
                continue;
            }
            if self.hide_third_party && g.third_party_managed_app.is_some() {
                continue;
            }
            if let Some(set) = category {
                if !set.contains(key.as_str()) {
                    continue;
                }
            } else if self.category.is_some() {
                continue;
            }
            if self.updates_only && (updates.is_empty() || !updates.contains(&g.id())) {
                continue;
            }
            if !parsed.modes_match(library.game_modes(g))
                || !parsed.tags_match_with_genres(library.store_tags(g), &g.genres)
                || !parsed.exo_match(g.exo_collection.as_deref())
            {
                continue;
            }
            // An entry is in a category when any of its copies is.
            if !resolved_categories.is_empty() {
                let copies = if has_copy_groups {
                    library.copies_of(&g.id())
                } else {
                    &[]
                };
                let ok = if copies.is_empty() {
                    resolved_categories
                        .iter()
                        .all(|sets| sets.iter().any(|set| set.contains(key.as_str())))
                } else {
                    resolved_categories.iter().all(|sets| {
                        sets.iter()
                            .any(|set| copies.iter().any(|c| set.contains(c.key_str().as_str())))
                    })
                };
                if !ok {
                    continue;
                }
            }
            if let (Some(q), Some(index)) = (&query, &index) {
                let Some(score) = index.score(ix, q, g) else {
                    continue;
                };
                scored.push((score, g.clone()));
            } else {
                games.push(g.clone());
            }
        }

        if query.is_some() {
            irori_core::util::sort_by(&mut scored, |a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| a.1.sort_title.cmp(&b.1.sort_title))
            });
            return scored.into_iter().map(|(_, g)| g).collect();
        }

        self.sort_filtered_games(games, library, user, plays)
    }

    fn sort_filtered_games(
        &self,
        mut games: Vec<Arc<GameInfo>>,
        library: &LibrarySnapshot,
        user: &UserData,
        plays: &crate::sessions::SessionStats,
    ) -> Vec<Arc<GameInfo>> {
        let played = |g: &GameInfo| {
            let key = g.key_str();
            user.playtime
                .get(key.as_str())
                .and_then(|p| p.last_played.as_deref())
                .and_then(irori_core::util::parse_rfc3339)
                .unwrap_or(i64::MIN)
        };
        let minutes = |g: &GameInfo| {
            let key = g.key_str();
            user.playtime
                .get(key.as_str())
                .map(|p| p.total_minutes)
                .unwrap_or(0)
        };
        let size = |g: &GameInfo| {
            g.install
                .as_ref()
                .map(|i| i.install_size_bytes)
                .unwrap_or(0)
        };
        match self.sort {
            LibrarySort::Title => {}
            LibrarySort::LastPlayed => {
                irori_core::util::sort_by_cached_key(&mut games, |g| std::cmp::Reverse(played(g)));
            }
            LibrarySort::Playtime => {
                irori_core::util::sort_by_cached_key(&mut games, |g| std::cmp::Reverse(minutes(g)));
            }
            LibrarySort::InstallSize => games.sort_by_key(|g| std::cmp::Reverse(size(g))),
            LibrarySort::InstalledFirst => games.sort_by_key(|g| !g.is_installed),
            // RFC 3339 and plain dates compare as text once cut to one length.
            LibrarySort::ReleaseDate => {
                let order = sort_by_borrowed_str(&games, self.descending, |g| {
                    library.release_date(g).map(|d| prefix_chars(d, 10))
                });
                return reorder_games(games, order);
            }
            LibrarySort::DateAdded => {
                let order = sort_by_borrowed_str(&games, self.descending, |g| {
                    let key = g.key_str();
                    g.date_added
                        .as_deref()
                        .or_else(|| user.first_seen.get(key.as_str()).map(String::as_str))
                        .map(|d| prefix_chars(d, 19))
                });
                return reorder_games(games, order);
            }
            LibrarySort::Score => {
                let provider = self.score_provider;
                return known_first(games, self.descending, |g| provider.score_in(library, g));
            }
            // Never played and unrated games come last either way.
            LibrarySort::TimesPlayed => {
                return known_first(games, self.descending, |g| {
                    let key = g.key_str();
                    plays.get(key.as_str()).map(|p| p.count).filter(|n| *n > 0)
                });
            }
            LibrarySort::Rating => {
                return known_first(games, self.descending, |g| {
                    let key = g.key_str();
                    user.ratings.get(key.as_str()).copied()
                });
            }
            LibrarySort::RecentActivity => {
                return known_first(games, self.descending, |g| {
                    let key = g.key_str();
                    recent_activity(
                        g.last_activity.as_deref(),
                        user.playtime
                            .get(key.as_str())
                            .and_then(|p| p.last_played.as_deref()),
                        g.date_added.as_deref(),
                    )
                });
            }
        }
        if self.descending {
            games.reverse();
        }
        games
    }
}

/// Unix time of a game's latest activity: the store's own activity time,
/// or Irori's last session when that is newer. Without a store time, the
/// newer of last played and the store's date added. All are RFC 3339;
/// `added` may be a bare `YYYY-MM-DD` (read as that day's midnight UTC).
pub fn recent_activity(
    store_activity: Option<&str>,
    last_played: Option<&str>,
    added: Option<&str>,
) -> Option<i64> {
    let played = last_played.and_then(parse_date_time);
    match store_activity.and_then(parse_date_time) {
        Some(at) => Some(at).max(played),
        None => played.max(added.and_then(parse_date_time)),
    }
}

/// Unix time of an RFC 3339 time or a bare `YYYY-MM-DD` (that day's
/// midnight UTC).
pub fn parse_date_time(s: &str) -> Option<i64> {
    irori_core::util::parse_date_time(s)
}

/// Prefix of at most `max` Unicode scalar values, without allocating.
fn prefix_chars(s: &str, max: usize) -> &str {
    s.char_indices()
        .nth(max)
        .map_or(s, |(idx, _)| s.get(..idx).unwrap_or(s))
}

fn sort_by_borrowed_str<'a>(
    games: &'a [Arc<GameInfo>],
    ascending: bool,
    key: impl Fn(&'a GameInfo) -> Option<&'a str>,
) -> Vec<usize> {
    let mut known: Vec<(usize, &'a str)> = Vec::with_capacity(games.len());
    let mut unknown: Vec<usize> = Vec::new();
    for (ix, g) in games.iter().enumerate() {
        match key(g) {
            Some(k) => known.push((ix, k)),
            None => unknown.push(ix),
        }
    }
    if ascending {
        irori_core::util::sort_by(&mut known, |a, b| a.1.cmp(b.1));
    } else {
        irori_core::util::sort_by(&mut known, |a, b| b.1.cmp(a.1));
    }
    known.into_iter().map(|(ix, _)| ix).chain(unknown).collect()
}

fn reorder_games(mut games: Vec<Arc<GameInfo>>, order: Vec<usize>) -> Vec<Arc<GameInfo>> {
    let mut slots: Vec<Option<Arc<GameInfo>>> = games.drain(..).map(Some).collect();
    order
        .into_iter()
        .filter_map(|ix| slots.get_mut(ix).and_then(Option::take))
        .collect()
}

/// Sort by `key`, largest first (oldest or lowest first when `ascending`),
/// with games whose key is unknown after all the others either way. Ties
/// keep their title order.
fn known_first<K: Ord>(
    games: Vec<Arc<GameInfo>>,
    ascending: bool,
    key: impl Fn(&GameInfo) -> Option<K>,
) -> Vec<Arc<GameInfo>> {
    let mut known: Vec<(K, Arc<GameInfo>)> = Vec::with_capacity(games.len());
    let mut unknown: Vec<Arc<GameInfo>> = Vec::new();
    for g in games {
        match key(&g) {
            Some(k) => known.push((k, g)),
            None => unknown.push(g),
        }
    }
    if ascending {
        irori_core::util::sort_by(&mut known, |a, b| a.0.cmp(&b.0));
    } else {
        irori_core::util::sort_by(&mut known, |a, b| b.0.cmp(&a.0));
    }
    let mut out = Vec::with_capacity(known.len() + unknown.len());
    out.extend(known.into_iter().map(|(_, g)| g));
    out.extend(unknown);
    out
}
