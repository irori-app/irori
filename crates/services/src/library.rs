//! The aggregated library across stores, and its filtering/sorting.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use irori_core::{Event, GameId, GameInfo, InstallPlatform, Runner};
use serde::{Deserialize, Serialize};

use crate::Backend;
use crate::search::{Query, SearchIndex};
use crate::userdata::UserData;

static REVISION: AtomicU64 = AtomicU64::new(0);

/// All visible (non-DLC) games of every store the user shows, sorted by
/// title. Copies of one game from several stores are one entry
/// ([`crate::copies`]): `games` holds its default copy and `other_copies`
/// the rest, and every copy keeps its own [`GameId`] for whatever is done
/// with it.
#[derive(Default)]
pub struct LibrarySnapshot {
    pub revision: u64,
    /// One game per library entry.
    pub games: Vec<Arc<GameInfo>>,
    /// The copies an entry in `games` stands for.
    pub other_copies: Vec<Arc<GameInfo>>,
    index: HashMap<GameId, usize>,
    /// Positions in `other_copies`.
    copy_index: HashMap<GameId, usize>,
    /// Every copy of each entry of several, the default one first.
    copies: HashMap<GameId, Arc<[GameId]>>,
    /// Account ids owning each game, for stores with several signed-in
    /// accounts (see [`irori_core::Store::game_owners`]).
    pub owners: HashMap<GameId, Vec<String>>,
    /// Folded search fields, built on the first search of this revision and
    /// cleared on minimize, game launch, or tray hide.
    search: parking_lot::RwLock<Option<Arc<SearchIndex>>>,
    /// Hidden games are behind a PIN not entered yet: nothing may show
    /// them (`crate::hidden_lock`).
    pub hidden_locked: bool,
}

impl LibrarySnapshot {
    /// A snapshot of `grouped` entries (tests and the library rebuild).
    pub fn new(
        revision: u64,
        grouped: crate::copies::Grouped,
        owners: HashMap<GameId, Vec<String>>,
    ) -> Self {
        let crate::copies::Grouped {
            entries,
            others,
            groups,
        } = grouped;
        let index = entries
            .iter()
            .enumerate()
            .map(|(ix, g)| (g.id(), ix))
            .collect();
        let copy_index = others
            .iter()
            .enumerate()
            .map(|(ix, g)| (g.id(), ix))
            .collect();
        let copies = groups
            .iter()
            .flat_map(|ids| ids.iter().map(move |id| (id.clone(), ids.clone())))
            .collect();
        Self {
            revision,
            games: entries,
            other_copies: others,
            index,
            copy_index,
            copies,
            owners,
            search: Default::default(),
            hidden_locked: false,
        }
    }

    /// Every game, each copy of an entry included.
    pub fn all_games(&self) -> impl Iterator<Item = &Arc<GameInfo>> {
        self.games.iter().chain(&self.other_copies)
    }

    /// Every copy of the entry `id` belongs to, the default one first;
    /// empty when it is the only one.
    pub fn copies_of(&self, id: &GameId) -> &[GameId] {
        self.copies.get(id).map_or(&[], |c| c)
    }

    /// The game `id`'s entry shows: its default copy.
    pub fn entry_of(&self, id: &GameId) -> Option<&Arc<GameInfo>> {
        match self.copies.get(id) {
            Some(copies) => self.get(copies.first()?),
            None => self.get(id),
        }
    }

    /// The copy of `id`'s entry from `runner`, when it has one.
    pub fn copy_on(&self, id: &GameId, runner: Runner) -> Option<&Arc<GameInfo>> {
        let copy = self.copies_of(id).iter().find(|c| c.runner == runner)?;
        self.get(copy)
    }

    /// The search index of these games, built on first use.
    pub fn search(&self) -> Arc<SearchIndex> {
        if let Some(index) = self.search.read().as_ref() {
            return Arc::clone(index);
        }
        let built = Arc::new(SearchIndex::build(&self.games));
        let mut guard = self.search.write();
        Arc::clone(guard.get_or_insert(built))
    }

    /// Drop the cached search index; the next search rebuilds it on demand.
    pub fn clear_search_index(&self) {
        *self.search.write() = None;
    }

    /// Any game of the library, a copy an entry stands for too.
    pub fn get(&self, id: &GameId) -> Option<&Arc<GameInfo>> {
        match self.index.get(id) {
            Some(&ix) => Some(&self.games[ix]),
            None => self.copy_index.get(id).map(|&ix| &self.other_copies[ix]),
        }
    }

    pub fn len(&self) -> usize {
        self.games.len()
    }

    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }

    /// Account ids of the signed-in accounts owning a game; empty when its
    /// store has only one.
    pub fn owners(&self, id: &GameId) -> &[String] {
        self.owners.get(id).map_or(&[], Vec::as_slice)
    }

    /// How many games of `runner` the library has, each copy counted.
    pub fn count(&self, runner: Runner) -> usize {
        self.all_games().filter(|g| g.runner() == runner).count()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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

/// Which review score source to sort and display when sorting by score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScoreProvider {
    Metacritic,
    OpenCritic,
    Igdb,
    /// Existing aggregated score (`GameInfo::rating`). Last so unknown values
    /// written by a newer Irori fall back cleanly.
    #[default]
    #[serde(other)]
    Default,
}

impl ScoreProvider {
    pub const ALL: [ScoreProvider; 4] = [
        ScoreProvider::Default,
        ScoreProvider::Metacritic,
        ScoreProvider::OpenCritic,
        ScoreProvider::Igdb,
    ];

    pub fn is_default(&self) -> bool {
        *self == ScoreProvider::Default
    }

    /// Score for `game` under this provider. Specific providers never fall
    /// back to `GameInfo::rating` or other providers.
    pub fn score_of(self, game: &GameInfo) -> Option<u8> {
        match self {
            ScoreProvider::Default => game.rating,
            ScoreProvider::Metacritic => game.scores.metacritic,
            ScoreProvider::OpenCritic => game.scores.opencritic,
            ScoreProvider::Igdb => game.scores.igdb,
        }
    }

    /// Short badge prefix shown on grid cards and list rows for specific
    /// providers (`"MC"`, `"OC"`, `"IGDB"`).
    pub fn short_label(self) -> Option<&'static str> {
        match self {
            ScoreProvider::Default => None,
            ScoreProvider::Metacritic => Some("MC"),
            ScoreProvider::OpenCritic => Some("OC"),
            ScoreProvider::Igdb => Some("IGDB"),
        }
    }

    /// Untranslated provider brand name (or `"Any"` for [`Self::Default`]).
    pub fn brand_name(self) -> &'static str {
        match self {
            ScoreProvider::Default => "Any",
            ScoreProvider::Metacritic => "Metacritic",
            ScoreProvider::OpenCritic => "OpenCritic",
            ScoreProvider::Igdb => "IGDB",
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
    pub fn apply_with(
        &self,
        library: &LibrarySnapshot,
        user: &UserData,
        updates: &std::collections::HashSet<GameId>,
        plays: &crate::sessions::SessionStats,
    ) -> Vec<Arc<GameInfo>> {
        let category = self.category.as_ref().and_then(|c| user.categories.get(c));
        let mut out: Vec<(i64, Arc<GameInfo>)> = Vec::with_capacity(library.games.len());
        let parsed = crate::search::ParsedQuery::new(&self.query);
        let query = Query::new(&parsed.text);
        let index = query.as_ref().map(|_| library.search());
        for (ix, g) in library.games.iter().enumerate() {
            // Shown by store, an entry is that store's copy.
            let g = match self.store {
                StoreFilter::Store(r) if g.runner() != r => match library.copy_on(&g.id(), r) {
                    Some(copy) => copy,
                    None => continue,
                },
                _ => g,
            };
            let key = g.id().key();
            let hidden = user.hidden.contains(&key);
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
            if let StoreFilter::Store(r) = self.store
                && g.runner() != r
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
            if self.favourites_only && !user.favourites.contains(&key) {
                continue;
            }
            if self.offline_capable_only && !g.can_run_offline {
                continue;
            }
            if self.hide_third_party && g.third_party_managed_app.is_some() {
                continue;
            }
            if let Some(set) = category {
                if !set.contains(&key) {
                    continue;
                }
            } else if self.category.is_some() {
                continue;
            }
            if self.updates_only && !updates.contains(&g.id()) {
                continue;
            }
            if !parsed.modes_match(&g.game_modes) || !parsed.tags_match(&g.store_tags) {
                continue;
            }
            // An entry is in a category when any of its copies is.
            if !parsed.categories.is_empty() {
                let mut keys: Vec<String> =
                    library.copies_of(&g.id()).iter().map(GameId::key).collect();
                if keys.is_empty() {
                    keys.push(key.clone());
                }
                if !parsed.categories_match(user, &keys) {
                    continue;
                }
            }
            let score = match (&query, &index) {
                (Some(q), Some(index)) => match index.score(ix, q, g) {
                    Some(s) => s,
                    None => continue,
                },
                _ => 0,
            };
            out.push((score, g.clone()));
        }

        if query.is_some() {
            irori_core::util::sort_by(&mut out, |a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| a.1.sort_title.cmp(&b.1.sort_title))
            });
            return out.into_iter().map(|(_, g)| g).collect();
        }

        let played = |g: &GameInfo| {
            user.playtime
                .get(&g.id().key())
                .and_then(|p| p.last_played.as_deref())
                .and_then(irori_core::util::parse_rfc3339)
                .unwrap_or(i64::MIN)
        };
        let minutes = |g: &GameInfo| {
            user.playtime
                .get(&g.id().key())
                .map(|p| p.total_minutes)
                .unwrap_or(0)
        };
        let size = |g: &GameInfo| {
            g.install
                .as_ref()
                .map(|i| i.install_size_bytes)
                .unwrap_or(0)
        };
        // RFC 3339 and plain dates compare as text once cut to one length.
        let added = |g: &GameInfo| {
            g.date_added
                .clone()
                .or_else(|| user.first_seen.get(&g.id().key()).cloned())
                .map(|d| d.chars().take(19).collect::<String>())
        };
        let released = |g: &GameInfo| {
            g.release_date
                .as_deref()
                .map(|d| d.chars().take(10).collect::<String>())
        };
        let mut games: Vec<Arc<GameInfo>> = out.into_iter().map(|(_, g)| g).collect();
        match self.sort {
            LibrarySort::Title => {}
            LibrarySort::LastPlayed => games.sort_by_key(|g| std::cmp::Reverse(played(g))),
            LibrarySort::Playtime => games.sort_by_key(|g| std::cmp::Reverse(minutes(g))),
            LibrarySort::InstallSize => games.sort_by_key(|g| std::cmp::Reverse(size(g))),
            LibrarySort::InstalledFirst => games.sort_by_key(|g| !g.is_installed),
            LibrarySort::ReleaseDate => return known_first(games, self.descending, released),
            LibrarySort::DateAdded => return known_first(games, self.descending, added),
            LibrarySort::Score => {
                let provider = self.score_provider;
                return known_first(games, self.descending, |g| provider.score_of(g));
            }
            // Never played and unrated games come last either way.
            LibrarySort::TimesPlayed => {
                return known_first(games, self.descending, |g| {
                    plays.get(&g.id().key()).map(|p| p.count).filter(|n| *n > 0)
                });
            }
            LibrarySort::Rating => {
                return known_first(games, self.descending, |g| {
                    user.ratings.get(&g.id().key()).copied()
                });
            }
            LibrarySort::RecentActivity => {
                return known_first(games, self.descending, |g| {
                    recent_activity(
                        g.last_activity.as_deref(),
                        user.playtime
                            .get(&g.id().key())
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

/// Sort by `key`, largest first (oldest or lowest first when `ascending`),
/// with games whose key is unknown after all the others either way. Ties
/// keep their title order.
fn known_first<K: Ord>(
    games: Vec<Arc<GameInfo>>,
    ascending: bool,
    key: impl Fn(&GameInfo) -> Option<K>,
) -> Vec<Arc<GameInfo>> {
    let (mut known, unknown): (Vec<_>, Vec<_>) = games
        .into_iter()
        .map(|g| (key(&g), g))
        .partition(|(k, _)| k.is_some());
    if ascending {
        irori_core::util::sort_by(&mut known, |a, b| a.0.cmp(&b.0));
    } else {
        irori_core::util::sort_by(&mut known, |a, b| b.0.cmp(&a.0));
    }
    known.into_iter().chain(unknown).map(|(_, g)| g).collect()
}

impl Backend {
    /// Current aggregated library.
    pub fn library(&self) -> Arc<LibrarySnapshot> {
        self.library.read().clone()
    }

    /// Look up any game, including DLCs (which the library hides).
    pub fn game(&self, id: &GameId) -> Option<Arc<GameInfo>> {
        if let Some(g) = self.library.read().get(id) {
            return Some(g.clone());
        }
        self.store(id.runner)?.game(&id.app_name)
    }

    /// Recently played games that still exist, most recent first.
    pub fn recent_games(&self, installed_only: bool) -> Vec<Arc<GameInfo>> {
        let lib = self.library();
        let user = self.userdata.snapshot();
        let max = self.settings.app().max_recent_games.max(1) as usize;
        user.recent_keys()
            .iter()
            .filter_map(|key| {
                let (runner, app) = key.split_once(':')?;
                lib.get(&GameId::new(Runner::from_id(runner)?, app))
                    .cloned()
            })
            .filter(|g| !installed_only || g.is_installed)
            .take(max)
            .collect()
    }

    /// Every value of `field` the library's games have before the field
    /// rules change them, most common first (the field manager's list).
    /// Walks the stores' games; call off the UI thread.
    pub fn field_values(
        &self,
        field: crate::field_rules::Field,
    ) -> Vec<crate::field_rules::FieldValue> {
        let games: Vec<Arc<GameInfo>> = self
            .stores
            .values()
            .flat_map(|s| s.games())
            .filter(|g| !g.is_dlc)
            .map(|g| {
                let mut g = (*g).clone();
                self.facts.complete(&mut g);
                self.store_facts.complete(&mut g);
                Arc::new(g)
            })
            .collect();
        crate::field_rules::values(&games, field)
    }

    pub(crate) fn rebuild_library(&self) {
        self.rebuild_library_inner(false);
    }

    pub(crate) fn finish_startup_library(&self) {
        self.rebuild_library_inner(true);
    }

    fn rebuild_library_inner(&self, mark_stores_ready: bool) {
        let user = self.userdata.snapshot();
        let tag_language =
            irori_steam_api::achievements::steam_language(&self.settings.app().ui_language);
        let program_icons = self.settings.app().ui.program_icon_art;
        let tag_limit = self.settings.app().steam_tag_limit;
        let has_field_rules = !user.field_rules.is_empty();
        let games: Vec<Arc<GameInfo>> = self
            .stores
            .values()
            .flat_map(|s| s.games())
            .filter(|g| !g.is_dlc)
            .map(|g| {
                let key = g.id().key();
                let override_entry = user.overrides.get(&key);
                let mut owned: Option<GameInfo> = override_entry
                    .filter(|o| o.would_change_display(g.as_ref()))
                    .map(|o| {
                        let mut cloned = (*g).clone();
                        if let Some(t) = &o.title
                            && *t != cloned.title
                        {
                            cloned
                                .alt_titles
                                .push(std::mem::replace(&mut cloned.title, t.clone()));
                        }
                        if let Some(c) = &o.art_cover {
                            cloned.art_cover = Some(c.clone());
                        }
                        if let Some(s) = &o.art_square {
                            cloned.art_square = Some(s.clone());
                        }
                        if let Some(w) = &o.art_wide {
                            cloned.art_wide = Some(w.clone());
                        }
                        if let Some(b) = &o.art_background {
                            cloned.art_background = Some(b.clone());
                        }
                        if let Some(l) = &o.art_logo {
                            cloned.art_logo = Some(l.clone());
                        }
                        cloned
                    });

                let current = owned.as_ref().unwrap_or(g.as_ref());
                if self.facts.would_complete(&key, current) {
                    self.facts
                        .complete(owned.get_or_insert_with(|| (*g).clone()));
                }
                let current = owned.as_ref().unwrap_or(g.as_ref());
                if self.store_facts.would_complete(&key, current) {
                    self.store_facts
                        .complete(owned.get_or_insert_with(|| (*g).clone()));
                }
                let current = owned.as_ref().unwrap_or(g.as_ref());
                if has_field_rules && user.field_rules.would_apply(current) {
                    user.field_rules
                        .apply(owned.get_or_insert_with(|| (*g).clone()));
                }
                if let Some(o) = override_entry
                    && o.would_change_metadata(owned.as_ref().unwrap_or(g.as_ref()))
                {
                    // After what was learned elsewhere: the user's details win.
                    o.apply_metadata(owned.get_or_insert_with(|| (*g).clone()));
                }
                let app = self
                    .steam_links
                    .linked(owned.as_ref().unwrap_or(g.as_ref()))
                    .app_id();
                let current = owned.as_ref().unwrap_or(g.as_ref());
                if self
                    .steam_tags
                    .would_complete(current, tag_language, app, tag_limit)
                {
                    self.steam_tags.complete(
                        owned.get_or_insert_with(|| (*g).clone()),
                        tag_language,
                        app,
                        tag_limit,
                    );
                }
                if let Some(modes) = override_entry.and_then(|o| o.game_modes.as_ref()) {
                    let normalized = irori_core::game_mode::normalized(modes.clone());
                    if normalized != owned.as_ref().unwrap_or(g.as_ref()).game_modes {
                        owned.get_or_insert_with(|| (*g).clone()).game_modes = normalized;
                    }
                }
                if program_icons {
                    let current = owned.as_ref().unwrap_or(g.as_ref());
                    if self.program_icons.would_complete(&key, current) {
                        self.program_icons
                            .complete(owned.get_or_insert_with(|| (*g).clone()));
                    }
                }

                match owned {
                    Some(mut modified) => {
                        let expected = irori_core::sort_key(&modified.title);
                        if modified.sort_title != expected {
                            modified.sort_title = expected;
                        }
                        Arc::new(modified)
                    }
                    None => {
                        // Reuse the store's `Arc<GameInfo>` without cloning when nothing
                        // changed and its sort key is already current.
                        let expected = irori_core::sort_key(&g.title);
                        if g.sort_title == expected {
                            g
                        } else {
                            let mut modified = (*g).clone();
                            modified.sort_title = expected;
                            Arc::new(modified)
                        }
                    }
                }
            })
            .collect();
        self.userdata.sync_library(&games);
        // Learn missing release dates and scores in the background; the
        // library is rebuilt once they arrive.
        self.seed_steam_links(&games);
        if !self.isolated && self.is_online() {
            let (b, list) = (self.clone(), games.clone());
            self.spawn(async move {
                let facts = b.facts.refresh(&list).await;
                let apps: Vec<u32> = list
                    .iter()
                    .filter_map(|g| b.steam_links.linked(g).app_id())
                    .collect();
                let tags = b.steam_tags.refresh(&apps, tag_language).await;
                if facts || tags {
                    b.rebuild_library();
                }
                // After the tags: a title found here brings its own.
                if b.match_steam_titles(&list).await {
                    b.rebuild_library();
                }
            });
        }
        // Read the icons of programs new or changed since the last rebuild;
        // the library is rebuilt once they are there.
        if program_icons {
            let (b, list) = (self.clone(), games.clone());
            self.spawn_blocking(move || {
                if b.program_icons.refresh(&list) {
                    b.rebuild_library();
                }
            });
        }
        let app = self.settings.app();
        let ui = &app.ui;
        let store_priority = ui.effective_store_priority();
        let mut grouped = crate::copies::group(games, &user, ui.group_copies, &store_priority);
        // Edits of a favourite, status or rating reach every copy.
        self.userdata.set_copy_groups(&grouped.groups);
        irori_core::util::sort_by(&mut grouped.entries, |a, b| {
            a.sort_title
                .cmp(&b.sort_title)
                .then(a.runner().cmp(&b.runner()))
        });
        let known: std::collections::HashSet<GameId> = grouped
            .entries
            .iter()
            .chain(&grouped.others)
            .map(|g| g.id())
            .collect();
        let owners = self
            .stores
            .values()
            .flat_map(|s| {
                let runner = s.runner();
                s.game_owners()
                    .into_iter()
                    .map(move |(app, ids)| (GameId::new(runner, app), ids))
            })
            .filter(|(id, _)| known.contains(id))
            .collect();
        let revision = REVISION.fetch_add(1, Ordering::Relaxed) + 1;
        let mut snapshot = LibrarySnapshot::new(revision, grouped, owners);
        snapshot.hidden_locked = self.hidden_locked();
        *self.library.write() = Arc::new(snapshot);
        if mark_stores_ready {
            self.last_refresh_rev.store(revision, Ordering::Release);
            // Emit `LibraryUpdated` before clearing `init_in_progress` and
            // signaling `stores_ready` so any mid-init `LibraryChanged` events
            // already buffered in the coalescer are guaranteed to sit behind
            // this revision, and `wait_until_stores_ready` callers observe the
            // broadcast immediately.
            self.bus.emit(Event::LibraryUpdated(revision));
            self.init_in_progress.store(false, Ordering::SeqCst);
            self.stores_ready.store(true, Ordering::Release);
            self.stores_ready_tx.send_replace(true);
            return;
        }
        if self.refresh_in_progress.load(Ordering::SeqCst) > 0 {
            self.last_refresh_rev.store(revision, Ordering::Release);
        }
        self.bus.emit(Event::LibraryUpdated(revision));
    }
}

#[cfg(test)]
mod tests;
