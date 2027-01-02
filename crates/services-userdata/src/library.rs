//! Aggregated library snapshot, metadata enrichment overlays, and filtering/sorting.

pub mod enrichment;
mod filter;
pub(crate) use enrichment::enrichment_for;
pub use enrichment::{
    EnrichmentBucket, EnrichmentMap, GameEnrichment, ScoreProvider, insert_enrichment,
    share_grouped_copy_scores,
};
pub use filter::{LibraryFilter, LibrarySort, StoreFilter, parse_date_time, recent_activity};

use std::collections::HashMap;
use std::sync::Arc;

use irori_core::{GameId, GameInfo, Runner};

use crate::search::SearchIndex;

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
    /// Pre-built `GameId` per entry in `games`, sharing `Arc<str>` with `index`
    /// so indexing passes clone `GameId` without heap allocations.
    entry_ids: Vec<GameId>,
    index: HashMap<GameId, usize>,
    /// Positions in `other_copies`.
    copy_index: HashMap<GameId, usize>,
    /// Every copy of each entry of several, the default one first.
    copies: HashMap<GameId, Arc<[GameId]>>,
    /// Parallel to `games` when `copies` is non-empty, for O(1) slice lookups.
    entry_copies: Vec<Option<Arc<[GameId]>>>,
    /// Account ids owning each game, for stores with several signed-in
    /// accounts (see [`irori_core::Store<irori_settings_schema::GameSettings>::game_owners`]).
    pub owners: HashMap<GameId, Vec<String>>,
    /// Per-game metadata overlays partitioned by runner so lookups borrow
    /// `app_name: &str` without allocating a `GameId`.
    pub(crate) enrichment: EnrichmentMap,
    /// Folded search fields, built on the first search of this revision and
    /// cleared on minimize, game launch, or tray hide.
    search: parking_lot::RwLock<Option<Arc<SearchIndex>>>,
    /// Hidden games are behind a PIN not entered yet: nothing may show
    /// them (`hidden_lock`).
    pub hidden_locked: bool,

    /// Store icons displaced by manual replacements. Only populated for
    /// edited titles so ordinary entries pay no extra per-game cost.
    pub original_icons: HashMap<GameId, String>,
}

impl LibrarySnapshot {
    /// A snapshot of `grouped` entries (tests and the library rebuild).
    pub fn new(
        revision: u64,
        grouped: crate::copies::Grouped,
        owners: HashMap<GameId, Vec<String>>,
    ) -> Self {
        Self::with_enrichment(revision, grouped, owners, Vec::new())
    }

    /// A snapshot of `grouped` entries with pre-built metadata overlays.
    pub fn with_enrichment(
        revision: u64,
        grouped: crate::copies::Grouped,
        owners: HashMap<GameId, Vec<String>>,
        enrichment: EnrichmentMap,
    ) -> Self {
        let crate::copies::Grouped {
            entries,
            others,
            groups,
        } = grouped;
        let mut entry_ids = Vec::with_capacity(entries.len());
        let mut index = HashMap::with_capacity(entries.len());
        for (ix, g) in entries.iter().enumerate() {
            let id = g.id();
            index.insert(id.clone(), ix);
            entry_ids.push(id);
        }
        let mut copy_index = HashMap::with_capacity(others.len());
        for (ix, g) in others.iter().enumerate() {
            copy_index.insert(g.id(), ix);
        }
        let copies: HashMap<GameId, Arc<[GameId]>> = groups
            .iter()
            .flat_map(|ids| ids.iter().map(move |id| (id.clone(), ids.clone())))
            .collect();
        let entry_copies = if copies.is_empty() {
            Vec::new()
        } else {
            entry_ids.iter().map(|id| copies.get(id).cloned()).collect()
        };
        Self {
            revision,
            games: entries,
            other_copies: others,
            entry_ids,
            index,
            copy_index,
            copies,
            entry_copies,
            owners,
            enrichment,
            search: Default::default(),
            hidden_locked: false,
            original_icons: HashMap::new(),
        }
    }

    /// Pre-built `GameId` for `games[ix]` (clones only `Arc<str>` refcount).
    pub(crate) fn entry_id(&self, ix: usize) -> Option<&GameId> {
        self.entry_ids.get(ix)
    }

    /// Copy group of `games[ix]` in O(1) without hashing or allocating `GameId`.
    pub(crate) fn copies_of_entry(&self, ix: usize) -> Option<&[GameId]> {
        self.entry_copies.get(ix).and_then(|c| c.as_deref())
    }

    /// Every game, each copy of an entry included.
    pub fn all_games(&self) -> impl Iterator<Item = &Arc<GameInfo>> {
        self.games.iter().chain(&self.other_copies)
    }

    pub fn games_with_copies(&self) -> std::borrow::Cow<'_, [Arc<GameInfo>]> {
        if self.other_copies.is_empty() {
            std::borrow::Cow::Borrowed(&self.games)
        } else {
            std::borrow::Cow::Owned(self.all_games().cloned().collect())
        }
    }

    /// Every copy of the entry `id` belongs to, the default one first;
    /// empty when it is the only one.
    pub fn copies_of(&self, id: &GameId) -> &[GameId] {
        self.copies.get(id).map_or(&[], |c| c)
    }

    /// Whether any entry in this snapshot has grouped copies.
    pub(crate) fn has_copy_groups(&self) -> bool {
        !self.copies.is_empty()
    }

    /// The game `id`'s entry shows: its default copy.
    pub fn entry_of(&self, id: &GameId) -> Option<&Arc<GameInfo>> {
        match self.copies.get(id) {
            Some(copies) => self.get(copies.first()?),
            None => self.get(id),
        }
    }

    /// The copy of `id`'s entry from `runner`, when it has one.
    pub fn copy_on(&self, id: &GameId, runner: &Runner) -> Option<&Arc<GameInfo>> {
        let copy = self.copies_of(id).iter().find(|c| &c.runner == runner)?;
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

    /// Whether the search index is currently cached in memory.
    pub fn has_cached_search_index(&self) -> bool {
        self.search.read().is_some()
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
    pub fn count(&self, runner: &Runner) -> usize {
        self.all_games()
            .filter(|g| g.runner_ref() == runner)
            .count()
    }
}
