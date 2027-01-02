//! The aggregated library across stores, and its filtering/sorting.

pub use irori_services_userdata::library::{
    EnrichmentMap, GameEnrichment, LibraryFilter, LibrarySnapshot, LibrarySort, ScoreProvider,
    StoreFilter, enrichment, parse_date_time, recent_activity,
};

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use irori_core::{Event, GameId, GameInfo, Runner};

use crate::Backend;

impl irori_services_userdata::service_types::PlayStatusPort for Backend {
    fn explicit_play_status(&self, game_key: &str) -> Option<crate::PlayStatus> {
        self.userdata
            .snapshot()
            .play_status
            .get(game_key)
            .map(|record| record.status)
    }
}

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

fn library_owners(
    grouped: &crate::copies::Grouped,
    raw_owners: Vec<(GameId, Vec<String>)>,
) -> HashMap<GameId, Vec<String>> {
    if raw_owners.is_empty() {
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
    /// Remove `ids` from smart category `smart_id`, clearing manual inclusions on
    /// their copies and inserting into `excluded_games` whenever
    /// `exclude_rule_match` returns true (i.e. the game would still match by rules).
    pub fn remove_from_smart_category_many(
        &self,
        smart_id: &str,
        ids: &[irori_core::GameId],
        exclude_rule_match: impl Fn(&irori_core::GameId) -> bool,
    ) {
        self.userdata
            .remove_from_smart_category_many(smart_id, ids, exclude_rule_match);
    }

    /// What smart categories read besides the library and the user data,
    /// as it is now (no I/O).
    pub fn category_inputs(&self) -> crate::smart_categories::Inputs {
        let game_prefixes = self
            .extension::<crate::extensions::PrefixHooks>()
            .map(|h| (h.game_prefixes)(self))
            .unwrap_or_default();
        crate::smart_categories::Inputs {
            hltb: self.metadata.hltb_times(),
            plays: crate::sessions::stats(),
            updates: self.updates(),
            achievements: self.cached_achievement_index(),
            game_prefixes,
        }
    }

    /// Manually exclude `game_key` from smart category `smart_id`.
    pub fn exclude_from_smart_category(&self, smart_id: &str, game_key: &str) {
        self.userdata
            .exclude_from_smart_category(smart_id, game_key);
    }

    /// Restore a manually excluded `game_key` to smart category `smart_id`.
    pub fn restore_to_smart_category(&self, smart_id: &str, game_key: &str) {
        self.userdata.restore_to_smart_category(smart_id, game_key);
    }

    /// Add `ids` to smart category `smart_id`, clearing any manual exclusion on
    /// their copies and inserting into `included_games` whenever `pin_manually`
    /// returns true (i.e. the game does not already match by rules).
    pub fn add_to_smart_category_many(
        &self,
        smart_id: &str,
        ids: &[irori_core::GameId],
        pin_manually: impl Fn(&irori_core::GameId) -> bool,
    ) {
        self.userdata
            .add_to_smart_category_many(smart_id, ids, pin_manually);
    }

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
        let app = self.settings.app();
        let tag_language = irori_steam_api::achievements::steam_language(&app.ui_language);
        let (program_icons, tag_limit) = (app.ui.program_icon_art, app.steam_tag_limit);
        let has_field_rules = !user.field_rules.is_empty();
        let mut original_icons = HashMap::new();
        let mut enrichment: EnrichmentMap = Vec::new();
        let games: Vec<Arc<GameInfo>> = {
            // Fixed lock acquisition order for sync enrichment reads; dropped before any `.await`.
            let facts = self.metadata.facts.read();
            let store_facts = self.metadata.store_facts.read();
            let steam_links = self.metadata.steam_links.read();
            let steam_tags = self.metadata.steam_tags.read();
            let fallback_art = self.metadata.fallback_art();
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
                        if let Some(replacement) = o.art_icon.as_ref()
                            && !o.is_art_cleared(irori_core::ArtSlotKind::Icon)
                            && let Some(icon) =
                                owned.as_ref().unwrap_or(g.as_ref()).art_icon.as_ref()
                            && icon != replacement
                        {
                            original_icons.insert(g.id(), icon.clone());
                        }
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
                        let icons = &self.metadata.program_icons;
                        if icons.would_complete(key.as_str(), owned.as_ref().unwrap_or(g.as_ref()))
                        {
                            icons.complete(owned.get_or_insert_with(|| (*g).clone()));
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
                    let app = steam_links
                        .linked_with_key(key.as_str(), &final_game)
                        .app_id();
                    facts.apply_enrichment(key.as_str(), &final_game, app, &mut overlay);
                    store_facts.apply_enrichment(key.as_str(), &final_game, &mut overlay);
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
            self.metadata.enqueue_auto_artwork_fill(new_keys);
        }
        // Learn missing release dates and scores in the background; the
        // library is rebuilt once they arrive.
        self.metadata.seed_steam_links(&games);
        self.metadata.seed_launchbox_art(&games);

        let should_online_refresh = !self.isolated && self.is_online();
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
        let owners = library_owners(&grouped, raw_owners);
        let revision = REVISION.fetch_add(1, Ordering::Relaxed) + 1;
        let mut snapshot = LibrarySnapshot::with_enrichment(revision, grouped, owners, enrichment);
        snapshot.hidden_locked = self.hidden_locked();
        snapshot.original_icons = original_icons;
        let snapshot = Arc::new(snapshot);
        *self.library.write() = Arc::clone(&snapshot);
        drop(rebuild_guard);
        self.metadata
            .maybe_auto_scrape_new_roms(snapshot.games_with_copies().as_ref(), mark_stores_ready);
        // Read the icons of programs new or changed since the last rebuild;
        // the library is rebuilt once they are there.
        if program_icons {
            let (b, snap) = (self.clone(), Arc::clone(&snapshot));
            self.spawn_blocking(move || {
                let changed = if snap.other_copies.is_empty() {
                    b.metadata.program_icons.refresh(&snap.games)
                } else {
                    let all: Vec<Arc<GameInfo>> = snap.all_games().cloned().collect();
                    b.metadata.program_icons.refresh(&all)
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
                    .filter_map(|g| b.metadata.steam_links.linked(g).app_id())
                    .collect();
                let (facts, tags) = tokio::join!(
                    b.metadata.facts.refresh_with(
                        list,
                        |g| b.metadata.steam_links.linked(g).app_id(),
                        || b.rebuild_library(),
                    ),
                    b.metadata.steam_tags.refresh(&apps, tag_language),
                );
                if facts || tags {
                    b.rebuild_library();
                }
                // After the tags: a title found here brings its own.
                if b.metadata.match_steam_titles(list).await {
                    b.rebuild_library();
                }
            });
        }
        if schedule_scores {
            self.metadata.queue_scores(false);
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
