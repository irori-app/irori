//! The aggregated library across stores, and its filtering/sorting.

mod enrichment;
mod filter;
pub(crate) use enrichment::{EnrichmentBucket, EnrichmentMap, enrichment_for};
pub use enrichment::{GameEnrichment, ScoreProvider};
pub use filter::{LibraryFilter, LibrarySort, StoreFilter, parse_date_time, recent_activity};

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use irori_core::{Event, GameId, GameInfo, Runner};

use crate::Backend;
use crate::search::SearchIndex;

static REVISION: AtomicU64 = AtomicU64::new(0);

/// Whether `game` belongs in the library: not a DLC, and not a store game
/// the user removed ([`crate::UserData::removed`]) unless it is installed,
/// so one installed later outside Irori or on a synced computer shows again.
fn in_library(user: &crate::UserData, game: &GameInfo) -> bool {
    !game.is_dlc
        && (game.is_installed
            || user.removed.is_empty()
            || !user.removed.contains_key(game.key_str().as_str()))
}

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
    enrichment: EnrichmentMap,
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
        Self::with_enrichment(revision, grouped, owners, Vec::new())
    }

    /// A snapshot of `grouped` entries with pre-built metadata overlays.
    fn with_enrichment(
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

    fn games_with_copies(&self) -> std::borrow::Cow<'_, [Arc<GameInfo>]> {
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
    pub(crate) fn clear_search_index(&self) {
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
    pub fn count(&self, runner: &Runner) -> usize {
        self.all_games()
            .filter(|g| g.runner_ref() == runner)
            .count()
    }
}

fn apply_display_overrides(cloned: &mut GameInfo, o: &irori_core::GameOverrides) {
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
    if let Some(m) = &o.art_media {
        let trimmed = m.trim();
        if trimmed.is_empty() {
            cloned.art_media.clear();
        } else {
            cloned.art_media = vec![trimmed.to_owned()];
        }
    }
    if let Some(i) = &o.art_icon {
        cloned.art_icon = Some(i.clone());
        cloned.custom_art_icon = true;
    }
}

impl Backend {
    /// Current aggregated library.
    pub fn library(&self) -> Arc<LibrarySnapshot> {
        self.library.read().clone()
    }

    /// Look up any game, including DLCs (which the library hides).
    /// Materializes enriched metadata for this single game when present.
    pub fn game(&self, id: &GameId) -> Option<Arc<GameInfo>> {
        if let Some(g) = self.library.read().enriched(id) {
            return Some(g);
        }
        self.store(&id.runner)?.game(&id.app_name)
    }

    /// Recently played games that still exist and are not hidden, most recent first.
    pub fn recent_games(&self, installed_only: bool) -> Vec<Arc<GameInfo>> {
        let lib = self.library();
        let user = self.userdata.snapshot();
        let max = self.settings.app().max_recent_games.max(1) as usize;
        user.recent_keys()
            .iter()
            .filter(|key| !user.hidden.contains(*key))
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
        let user = self.userdata.snapshot();
        let games: Vec<Arc<GameInfo>> = self
            .stores
            .read()
            .values()
            .flat_map(|s| s.games())
            .filter(|g| in_library(&user, g))
            .collect();
        crate::field_rules::values(&games, field)
    }

    pub fn rebuild_library(&self) {
        self.rebuild_library_inner(false);
    }

    pub(crate) fn finish_startup_library(&self) {
        self.rebuild_library_inner(true);
    }

    fn rebuild_library_inner(&self, mark_stores_ready: bool) {
        let rebuild_guard = self.library_rebuild.lock();
        let user = self.userdata.snapshot();
        let tag_language =
            irori_steam_api::achievements::steam_language(&self.settings.app().ui_language);
        let program_icons = self.settings.app().ui.program_icon_art;
        let tag_limit = self.settings.app().steam_tag_limit;
        let has_field_rules = !user.field_rules.is_empty();
        let mut enrichment: EnrichmentMap = Vec::new();
        let games: Vec<Arc<GameInfo>> = {
            // Fixed lock acquisition order for sync enrichment reads; dropped before any `.await`.
            let facts = self.facts.read();
            let store_facts = self.store_facts.read();
            let steam_links = self.steam_links.read();
            let steam_tags = self.steam_tags.read();
            let fallback_art = self.fallback_art();
            self.stores
                .read()
                .values()
                .flat_map(|s| s.games())
                .filter(|g| in_library(&user, g))
                .map(|g| {
                    let key = g.key_str();
                    let override_entry = user.overrides.get(key.as_str());
                    let cleared = override_entry.map(|o| &o.cleared_art);
                    // Apply learned gap-fill metadata and artwork strictly
                    // before FieldRules and GameOverrides, cloning only when
                    // an empty field is actually populated.
                    let mut owned: Option<GameInfo> = store_facts
                        .would_fill_gaps(key.as_str(), g.as_ref(), cleared)
                        .then(|| {
                            let mut cloned = (*g).clone();
                            store_facts.apply_gaps(key.as_str(), &mut cloned, cleared);
                            cloned
                        });
                    if let Some(o) = override_entry
                        && o.would_change_display(owned.as_ref().unwrap_or(g.as_ref()))
                    {
                        apply_display_overrides(owned.get_or_insert_with(|| (*g).clone()), o);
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
                    if program_icons
                        && !override_entry
                            .is_some_and(|o| o.is_art_cleared(irori_core::ArtSlotKind::Icon))
                    {
                        let current = owned.as_ref().unwrap_or(g.as_ref());
                        if self.program_icons.would_complete(key.as_str(), current) {
                            self.program_icons
                                .complete(owned.get_or_insert_with(|| (*g).clone()));
                        }
                    }
                    fallback_art.apply(key.as_str(), g.as_ref(), override_entry, &mut owned);

                    let final_game = match owned {
                        Some(mut modified) => {
                            let expected = irori_core::sort_key(&modified.title);
                            if modified.sort_title != expected {
                                modified.sort_title = expected;
                            }
                            Arc::new(modified)
                        }
                        None => {
                            // Reuse the store's `Arc<GameInfo>` without cloning when nothing
                            // changed and its sort key is already populated.
                            if !g.sort_title.is_empty() || g.title.trim().is_empty() {
                                g
                            } else {
                                let mut modified = (*g).clone();
                                modified.sort_title = irori_core::sort_key(&modified.title);
                                Arc::new(modified)
                            }
                        }
                    };

                    // Attach enrichment (GamesDB facts, store-page facts, Steam tags,
                    // and game-mode overrides) out-of-line so store `Arc<GameInfo>`
                    // allocations remain shared across the snapshot.
                    let mut overlay = GameEnrichment::default();
                    facts.apply_enrichment(key.as_str(), &final_game, &mut overlay);
                    store_facts.apply_enrichment(key.as_str(), &final_game, &mut overlay);
                    let app = steam_links
                        .linked_with_key(key.as_str(), &final_game)
                        .app_id();
                    overlay.store_tags =
                        steam_tags.resolve(&final_game, tag_language, app, tag_limit);
                    apply_game_mode_override(override_entry, &final_game, &mut overlay);
                    if !overlay.is_empty() {
                        enrichment::insert_enrichment(
                            &mut enrichment,
                            final_game.runner_ref(),
                            &final_game.app_name,
                            overlay,
                        );
                    }

                    final_game
                })
                .collect()
        };
        let (new_keys, had_existing_first_seen) = self.userdata.sync_library(&games);
        let schedule_scores = mark_stores_ready || !new_keys.is_empty();
        if had_existing_first_seen && !new_keys.is_empty() {
            self.enqueue_auto_artwork_fill(new_keys);
        }
        // Learn missing release dates and scores in the background; the
        // library is rebuilt once they arrive.
        self.seed_steam_links(&games);
        self.seed_launchbox_art(&games);

        let should_online_refresh = !self.isolated && self.is_online();
        let app = self.settings.app();
        let ui = &app.ui;
        let store_priority = ui.effective_store_priority();
        let (non_auto_group, raw_owners) = self.collect_copy_grouping_inputs();
        let mut grouped = crate::copies::group_with_enrichment(
            games,
            &user,
            ui.group_copies,
            &store_priority,
            &non_auto_group,
            &enrichment,
        );
        enrichment::share_grouped_copy_scores(&grouped, &mut enrichment);
        // Edits of a favourite, status or rating reach every copy.
        self.userdata.set_copy_groups(&grouped.groups);
        irori_core::util::sort_by(&mut grouped.entries, |a, b| {
            a.sort_title
                .cmp(&b.sort_title)
                .then(a.runner_ref().cmp(b.runner_ref()))
        });
        let owners = if raw_owners.is_empty() {
            HashMap::new()
        } else {
            let known: std::collections::HashSet<GameId> = grouped
                .entries
                .iter()
                .chain(&grouped.others)
                .map(|g| g.id())
                .collect();
            raw_owners
                .into_iter()
                .filter(|(id, _)| known.contains(id))
                .collect()
        };
        let revision = REVISION.fetch_add(1, Ordering::Relaxed) + 1;
        let mut snapshot = LibrarySnapshot::with_enrichment(revision, grouped, owners, enrichment);
        snapshot.hidden_locked = self.hidden_locked();
        let snapshot = Arc::new(snapshot);
        *self.library.write() = Arc::clone(&snapshot);
        drop(rebuild_guard);
        self.maybe_auto_scrape_new_roms(snapshot.games_with_copies().as_ref(), mark_stores_ready);
        // Read the icons of programs new or changed since the last rebuild;
        // the library is rebuilt once they are there.
        if program_icons {
            let (b, snap) = (self.clone(), Arc::clone(&snapshot));
            self.spawn_blocking(move || {
                let changed = if snap.other_copies.is_empty() {
                    b.program_icons.refresh(&snap.games)
                } else {
                    let all: Vec<Arc<GameInfo>> = snap.all_games().cloned().collect();
                    b.program_icons.refresh(&all)
                };
                if changed {
                    b.rebuild_library();
                }
            });
        }
        // Spawn after publishing the snapshot so `match_steam_titles` observes
        // this revision's enriched release dates when disambiguating remakes.
        if should_online_refresh {
            let (b, snap) = (self.clone(), Arc::clone(&snapshot));
            self.spawn(async move {
                let games = snap.games_with_copies();
                let list = games.as_ref();
                let apps: Vec<u32> = list
                    .iter()
                    .filter_map(|g| b.steam_links.linked(g).app_id())
                    .collect();
                let (facts, tags) = tokio::join!(
                    b.facts.refresh_with(
                        list,
                        |g| b.steam_links.linked(g).app_id(),
                        || b.rebuild_library(),
                    ),
                    b.steam_tags.refresh(&apps, tag_language),
                );
                if facts || tags {
                    b.rebuild_library();
                }
                // After the tags: a title found here brings its own.
                if b.match_steam_titles(list).await {
                    b.rebuild_library();
                }
            });
        }
        if schedule_scores {
            self.queue_scores(false);
        }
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

    fn collect_copy_grouping_inputs(
        &self,
    ) -> (
        std::collections::HashSet<Runner>,
        Vec<(GameId, Vec<String>)>,
    ) {
        let mut non_auto_group =
            std::collections::HashSet::from([Runner::Sideload, Runner::Emulation]);
        let stores = self.stores.read();
        for s in stores.values() {
            if s.descriptor().capabilities.auto_group_copies {
                non_auto_group.remove(&s.runner());
            } else {
                non_auto_group.insert(s.runner());
            }
        }
        let raw_owners = stores
            .values()
            .flat_map(|s| {
                let runner = s.runner();
                s.game_owners()
                    .into_iter()
                    .map(move |(app, ids)| (GameId::new(runner.clone(), app), ids))
            })
            .collect();
        (non_auto_group, raw_owners)
    }
}

fn apply_game_mode_override(
    override_entry: Option<&irori_core::GameOverrides>,
    final_game: &GameInfo,
    overlay: &mut GameEnrichment,
) {
    let Some(modes) = override_entry.and_then(|o| o.game_modes.as_ref()) else {
        return;
    };
    let normalized = irori_core::game_mode::normalized(modes.clone());
    let current_modes = overlay
        .game_modes
        .as_deref()
        .unwrap_or(&final_game.game_modes);
    if normalized.as_slice() != current_modes {
        overlay.game_modes = if normalized == final_game.game_modes {
            None
        } else {
            Some(Arc::from(normalized))
        };
    }
}

#[cfg(test)]
mod tests;
