//! Thread-safe persisted [`super::UserData`] store and mutation API.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{Event, EventBus, GameId, GameInfo, Paths, game::GameOverrides, util};
use irori_core_io::json_store;
use parking_lot::RwLock;

use super::helpers::{
    LibrarySync, add_smart_games, apply_play_status, exclude_smart_game, grown_totals,
    later_last_played, rate, remove_smart_games, rename_category, restore_smart_game, set_look,
    split_store_playtime, toggle,
};
use super::{BulkSnapshot, UserData, adjusted, edit_overrides, put_overrides, set_record_seconds};
use crate::journal::{self, JournalEntry, LeftOff};
use crate::play_status::PlayStatus;
use crate::smart_categories::{CategoryLook, CategoryRef, SmartCategory};

pub struct UserDataService {
    data: RwLock<Arc<UserData>>,
    bus: EventBus,
    /// Each copy's key → the keys of every copy of its entry, as the
    /// library last grouped them.
    copies: RwLock<Arc<HashMap<String, Arc<[String]>>>>,
}

/// `keys` with every other copy of their entries (`groups`), each once,
/// in order.
pub(super) fn with_copies(
    groups: &HashMap<String, Arc<[String]>>,
    keys: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in keys {
        if let Some(group) = groups.get(&key) {
            for k in group.iter() {
                if !out.contains(k) {
                    out.push(k.clone());
                }
            }
        } else if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

pub(super) fn file() -> PathBuf {
    Paths::get().state_dir().join("library.json")
}

impl UserDataService {
    pub fn load(bus: EventBus) -> Self {
        Self {
            data: RwLock::new(Arc::new({
                let mut data: UserData = json_store::read_or_default(&file());
                data.migrate();
                data
            })),
            bus,
            copies: RwLock::default(),
        }
    }

    /// Follow how the library groups copies (each group the copies of one
    /// entry), so a favourite, hidden flag, play status or rating set on
    /// one copy is set on all of them.
    pub fn set_copy_groups(&self, groups: &[Arc<[GameId]>]) {
        let mut map = HashMap::new();
        for group in groups {
            let keys: Arc<[String]> = group.iter().map(GameId::key).collect();
            for key in keys.iter() {
                map.insert(key.clone(), keys.clone());
            }
        }
        *self.copies.write() = Arc::new(map);
    }

    /// The keys of `ids` and of every other copy of their entries.
    pub(crate) fn keys_with_copies(&self, ids: &[GameId]) -> Vec<String> {
        with_copies(&self.copies.read(), ids.iter().map(GameId::key))
    }

    pub fn snapshot(&self) -> Arc<UserData> {
        self.data.read().clone()
    }

    /// Mutate, persist, and announce. `game` scopes the change event.
    pub fn update(&self, game: Option<&GameId>, f: impl FnOnce(&mut UserData)) {
        self.update_if(game, |d| {
            f(d);
            true
        });
    }

    /// [`UserDataService::update`] when `f` returns true; otherwise its
    /// changes are dropped and nothing is written or announced.
    pub fn update_if(&self, game: Option<&GameId>, f: impl FnOnce(&mut UserData) -> bool) {
        self.update_with_prev(game, |_, next| f(next));
    }

    fn update_with_prev(
        &self,
        game: Option<&GameId>,
        f: impl FnOnce(&UserData, &mut UserData) -> bool,
    ) {
        let snapshot = {
            let mut guard = self.data.write();
            let mut next = (**guard).clone();
            if !f(&guard, &mut next) {
                return;
            }
            // An older Irori reads the notes from their mirror; rebuild only
            // when journal notes actually changed.
            if next.journal != guard.journal {
                next.legacy_journal = journal::mirror(&next.journal);
            }
            *guard = Arc::new(next);
            guard.clone()
        };
        if let Err(e) = json_store::write_compact(&file(), &*snapshot) {
            tracing::error!("saving library data: {e:#}");
        }
        match game {
            Some(id) => self.bus.emit(Event::GameChanged(id.clone())),
            None => self.bus.emit(Event::SettingsChanged),
        }
    }

    /// Mark or unmark a game (every copy of its entry) as a favourite.
    pub fn set_favourite(&self, id: &GameId, on: bool) {
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| toggle(&mut d.favourites, &keys, on));
    }

    /// Pin or unpin a game in the sidebar, deduplicating across store copies.
    pub fn set_game_pinned(&self, id: &GameId, pinned: bool) {
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        let primary = id.key();
        self.update_if(Some(id), |d| {
            let had = d.pinned_games.iter().any(|k| keys.contains(k));
            if pinned {
                if had {
                    return false;
                }
                d.pinned_games.push(primary.clone());
                true
            } else {
                if !had {
                    return false;
                }
                d.pinned_games.retain(|k| !keys.contains(k));
                true
            }
        });
    }

    /// Move pinned game `from` to `to`'s slot in the sidebar pinned games list,
    /// matching across store copies.
    pub fn move_pinned_game(&self, from: &GameId, to: &GameId) {
        let from_keys = self.keys_with_copies(std::slice::from_ref(from));
        let to_keys = self.keys_with_copies(std::slice::from_ref(to));
        self.update_if(None, |d| d.move_pinned_game(&from_keys, &to_keys));
    }

    /// Mark or unmark several games as favourites in one change.
    pub fn set_favourites(&self, ids: &[GameId], on: bool) {
        let keys = self.keys_with_copies(ids);
        self.update(None, |d| toggle(&mut d.favourites, &keys, on));
    }

    /// Hide or unhide several games in one change.
    pub fn set_hidden_many(&self, ids: &[GameId], on: bool) {
        let keys = self.keys_with_copies(ids);
        self.update(None, |d| toggle(&mut d.hidden, &keys, on));
    }

    /// Add several games to `category`, or take them out, in one change.
    pub fn set_category_many(&self, ids: &[GameId], category: &str, on: bool) {
        self.update(None, |d| {
            let games = d.categories.entry(category.to_string()).or_default();
            for id in ids {
                if on {
                    games.insert(id.key());
                } else {
                    games.remove(&id.key());
                }
            }
        });
    }

    /// Rate a game from 1 to [`super::MAX_RATING`] stars, or clear its rating with
    /// `None` (or 0). Larger values count as the most stars.
    pub fn set_rating(&self, id: &GameId, stars: Option<u8>) {
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| {
            for key in keys {
                rate(d, key, stars);
            }
        });
    }

    /// Hide or unhide a game (every copy of its entry).
    pub fn set_hidden(&self, id: &GameId, on: bool) {
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| toggle(&mut d.hidden, &keys, on));
    }

    /// Follow or unfollow a game (every copy of its entry) in News.
    pub fn set_news_followed(&self, id: &GameId, on: bool) {
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| {
            toggle(&mut d.news_followed, &keys, on);
            if on {
                toggle(&mut d.news_muted, &keys, false);
            }
        });
        self.bus.emit(Event::NewsChanged);
    }

    /// Mute or unmute a game (every copy of its entry) in the unified News feed.
    pub fn set_news_muted(&self, id: &GameId, on: bool) {
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| {
            toggle(&mut d.news_muted, &keys, on);
            if on {
                toggle(&mut d.news_followed, &keys, false);
            }
        });
        self.bus.emit(Event::NewsChanged);
    }

    pub fn set_category(&self, id: &GameId, category: &str, on: bool) {
        self.update(Some(id), |d| {
            let set = d.categories.entry(category.to_string()).or_default();
            if on {
                set.insert(id.key());
            } else {
                set.remove(&id.key());
            }
        });
    }

    pub fn create_category(&self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.update(None, |d| {
            d.categories.entry(name.to_string()).or_default();
        });
    }

    pub fn rename_category(&self, from: &str, to: &str) {
        let to = to.trim();
        if to.is_empty() || from == to {
            return;
        }
        self.update(None, |d| rename_category(d, from, to));
    }

    pub fn delete_category(&self, name: &str) {
        self.update(None, |d| {
            d.categories.remove(name);
            d.category_looks.remove(name);
        });
    }

    /// Save a smart category: a new one with `id` `None` (its id is
    /// returned), else the one of `id` replaced.
    pub fn save_smart_category(&self, id: Option<&str>, category: SmartCategory) -> String {
        let id = id.map_or_else(crate::smart_categories::new_id, str::to_owned);
        let key = id.clone();
        self.update(None, move |d| {
            d.smart_categories.insert(key, category);
        });
        id
    }

    pub fn delete_smart_category(&self, id: &str) {
        self.update_if(None, |d| d.smart_categories.remove(id).is_some());
    }

    /// Manually leave `game_key` out of smart category `smart_id`.
    pub fn exclude_from_smart_category(&self, smart_id: &str, game_key: &str) {
        self.update_if(None, |d| exclude_smart_game(d, smart_id, game_key));
    }

    /// Put a manually excluded `game_key` back into smart category `smart_id`.
    pub fn restore_to_smart_category(&self, smart_id: &str, game_key: &str) {
        self.update_if(None, |d| restore_smart_game(d, smart_id, game_key));
    }

    /// Add `ids` to smart category `smart_id`, clearing any manual exclusions
    /// on their copies and inserting into `included_games` whenever
    /// `pin_manually` returns true (game does not already match by rules).
    pub fn add_to_smart_category_many(
        &self,
        smart_id: &str,
        ids: &[GameId],
        pin_manually: impl Fn(&GameId) -> bool,
    ) {
        let plans: Vec<(String, Vec<String>, bool)> = ids
            .iter()
            .map(|id| {
                (
                    id.key(),
                    self.keys_with_copies(std::slice::from_ref(id)),
                    pin_manually(id),
                )
            })
            .collect();
        self.update_if(None, |d| add_smart_games(d, smart_id, &plans));
    }

    /// Remove `ids` from smart category `smart_id`, clearing manual inclusions
    /// on their copies and inserting into `excluded_games` whenever
    /// `exclude_rule_match` returns true (game would still match by rules).
    pub fn remove_from_smart_category_many(
        &self,
        smart_id: &str,
        ids: &[GameId],
        exclude_rule_match: impl Fn(&GameId) -> bool,
    ) {
        let plans: Vec<(String, Vec<String>, bool)> = ids
            .iter()
            .map(|id| {
                (
                    id.key(),
                    self.keys_with_copies(std::slice::from_ref(id)),
                    exclude_rule_match(id),
                )
            })
            .collect();
        self.update_if(None, |d| remove_smart_games(d, smart_id, &plans));
    }

    /// Pin, unpin or colour a category of either kind.
    pub fn set_category_look(&self, category: &CategoryRef, look: CategoryLook) {
        self.update_if(None, |d| set_look(d, category, look));
    }

    /// Set a game's play status, or clear it with `None`.
    pub fn set_play_status(&self, id: &GameId, status: Option<PlayStatus>) {
        let now = util::now_rfc3339();
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| apply_play_status(d, &keys, status, &now));
    }

    /// Set or clear the play status of several games in one change.
    pub fn set_play_status_many(&self, ids: &[GameId], status: Option<PlayStatus>) {
        let now = util::now_rfc3339();
        let keys = self.keys_with_copies(ids);
        self.update(None, |d| apply_play_status(d, &keys, status, &now));
    }

    /// Set how many games the user means to beat in `year`; `None` or zero
    /// removes the goal.
    pub fn set_backlog_goal(&self, year: i32, goal: Option<u32>) {
        self.update(None, |d| match goal.filter(|g| *g > 0) {
            Some(goal) => {
                d.backlog_goals.insert(year, goal);
            }
            None => {
                d.backlog_goals.remove(&year);
            }
        });
    }

    /// The current values of `ids`, to undo a bulk edit with [`Self::restore`].
    pub fn capture(&self, ids: &[GameId]) -> BulkSnapshot {
        self.snapshot().capture_keys(self.keys_with_copies(ids))
    }

    /// Put games back as [`Self::capture`] saw them.
    pub fn restore(&self, snap: &BulkSnapshot) {
        let mut overrides_changed = false;
        self.update_with_prev(None, |prev, d| {
            d.restore(snap);
            overrides_changed = d.overrides != prev.overrides;
            true
        });
        if overrides_changed && let Some(id) = snap.first_game_id() {
            self.bus.emit(Event::GameChanged(id));
        }
    }

    /// Write one of a game's notes on `day`: the note of `entry.id`, or a
    /// new one when it has none. A note with nothing in it is removed.
    /// Returns the note's id.
    pub fn set_journal_entry(
        &self,
        id: &GameId,
        day: chrono::NaiveDate,
        entry: JournalEntry,
    ) -> String {
        let now = util::now_rfc3339();
        let mut note = String::new();
        self.update(Some(id), |d| {
            note = journal::put(&mut d.journal, &id.key(), day, entry, &now);
        });
        note
    }

    /// Delete one of a game's notes; returns it with its day, to put back
    /// with [`Self::restore_journal_entry`].
    pub fn remove_journal_entry(
        &self,
        id: &GameId,
        note: &str,
    ) -> Option<(chrono::NaiveDate, JournalEntry)> {
        let mut removed = None;
        self.update_if(Some(id), |d| {
            removed = journal::remove(&mut d.journal, &id.key(), note);
            removed.is_some()
        });
        removed
    }

    /// Write where the user left off in a game, or clear it with an empty
    /// text. Returns what was there before, to put back with
    /// [`Self::restore_left_off`].
    pub fn set_left_off(&self, id: &GameId, text: &str) -> Option<LeftOff> {
        let now = util::now_rfc3339();
        let key = id.key();
        let mut before = None;
        self.update_if(Some(id), |d| {
            before = d.left_off.get(&key).cloned();
            let next = LeftOff::new(text, &now);
            if before.as_ref().map(|b| &b.text) == next.as_ref().map(|n| &n.text) {
                return false;
            }
            match next {
                Some(next) => d.left_off.insert(key.clone(), next),
                None => d.left_off.remove(&key),
            };
            true
        });
        before
    }

    /// Put back where the user left off as [`Self::set_left_off`] found it
    /// (Undo).
    pub fn restore_left_off(&self, id: &GameId, before: Option<LeftOff>) {
        let key = id.key();
        self.update(Some(id), |d| match before {
            Some(before) => {
                d.left_off.insert(key, before);
            }
            None => {
                d.left_off.remove(&key);
            }
        });
    }

    /// Put back a note [`Self::remove_journal_entry`] took, as it was.
    pub fn restore_journal_entry(&self, id: &GameId, day: chrono::NaiveDate, entry: JournalEntry) {
        let updated = entry.updated.clone();
        self.update(Some(id), |d| {
            journal::put(&mut d.journal, &id.key(), day, entry, &updated);
        });
    }

    /// Drop one game (every copy of its entry) from the recently played list
    /// and keep it out of the playtime fallback until it is launched again.
    pub fn remove_recent(&self, id: &GameId) {
        let keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| {
            d.recent.retain(|k| !keys.contains(k));
            d.recent_dismissed.extend(keys);
        });
    }

    pub fn clear_recent(&self) {
        self.update(None, |d| {
            d.recent.clear();
            let played: Vec<String> = d
                .playtime
                .iter()
                .filter(|(_, r)| r.last_played.is_some())
                .map(|(k, _)| k.clone())
                .collect();
            d.recent_dismissed.extend(played);
        });
    }

    /// Replace a game's title, art and game modes. How it joins other
    /// stores' copies stays: [`UserDataService::combine_copies`] and its
    /// siblings change that; so do its links and details
    /// ([`UserDataService::set_metadata`]).
    pub fn set_overrides(&self, id: &GameId, mut o: GameOverrides) {
        self.update(Some(id), |d| {
            if let Some(old) = d.overrides.get(&id.key()) {
                o.copy_of = old.copy_of.clone();
                o.default_copy = old.default_copy;
                o.links = old.links.clone();
                o.developer = old.developer.clone();
                o.publisher = old.publisher.clone();
                o.genres = old.genres.clone();
                o.manual_path = old.manual_path.clone();
            }
            put_overrides(d, &id.key(), o);
        });
    }

    /// Change the developer, publisher or genres of several games at once
    /// ("Edit details…"); what `edit` leaves out stays.
    pub fn set_metadata(&self, ids: &[GameId], edit: &irori_core::MetadataEdit) {
        if ids.is_empty() || edit.is_empty() {
            return;
        }
        // A game's event, so the library is rebuilt with the new details.
        self.update(ids.first(), |d| {
            for id in ids {
                edit_overrides(d, &id.key(), |o| edit.apply(o));
            }
        });
    }

    /// Make `value` of `field` show as `to` across the library (empty
    /// removes it), or with `None` as itself again.
    pub fn set_field_rule(&self, field: crate::field_rules::Field, value: &str, to: Option<&str>) {
        self.update_with_prev(None, |prev, d| {
            d.field_rules.set(field, value, to);
            d.field_rules != prev.field_rules
        });
    }

    /// Keep `links` with `id` (its "Links" section), in their order; an
    /// empty list removes them.
    pub fn set_links(&self, id: &GameId, links: Vec<irori_core::GameLink>) {
        self.update(Some(id), |d| {
            edit_overrides(d, &id.key(), |o| o.links = links)
        });
    }

    /// Set or clear the user's local manual file path for `id`.
    pub fn set_manual_path(&self, id: &GameId, path: Option<String>) {
        let cleaned = path.and_then(|raw| {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        self.update(Some(id), |d| {
            edit_overrides(d, &id.key(), |o| o.manual_path = cleaned)
        });
    }

    /// Make `ids` (two or more games, from different stores) one library
    /// entry: each joins the first. The first stays the default copy unless
    /// another one is installed.
    pub fn combine_copies(&self, ids: &[GameId]) {
        let Some((first, rest)) = ids.split_first() else {
            return;
        };
        let keys: Vec<String> = ids.iter().map(GameId::key).collect();
        // A game's event, so the library is rebuilt with the new entry.
        self.update(Some(first), |d| {
            d.share_between(&keys);
            let target = first.key();
            edit_overrides(d, &target, |o| {
                if o.copy_of.as_deref() == Some("") {
                    o.copy_of = None;
                }
                o.default_copy = true;
            });
            for id in rest {
                edit_overrides(d, &id.key(), |o| {
                    o.copy_of = Some(target.clone());
                    o.default_copy = false;
                });
            }
        });
    }

    /// Take `id` out of the entry it shares with `group` (every copy of
    /// the entry, `id` among them): it stands alone from now on, and the
    /// others stay together.
    pub fn separate_copy(&self, id: &GameId, group: &[GameId]) {
        let key = id.key();
        let rest: Vec<String> = group
            .iter()
            .map(GameId::key)
            .filter(|k| *k != key)
            .collect();
        self.update(Some(id), |d| {
            edit_overrides(d, &key, |o| {
                o.copy_of = Some(String::new());
                o.default_copy = false;
            });
            // Copies joined to this one join another of the rest instead.
            if let Some(anchor) = rest.first() {
                for other in &rest {
                    edit_overrides(d, other, |o| {
                        if o.copy_of.as_deref() == Some(key.as_str()) {
                            o.copy_of = (other != anchor).then(|| anchor.clone());
                        }
                    });
                }
            }
        });
    }

    /// Show every copy of `group` as an entry of its own.
    pub fn separate_copies(&self, group: &[GameId]) {
        let Some(first) = group.first() else {
            return;
        };
        self.update(Some(first), |d| {
            for id in group {
                edit_overrides(d, &id.key(), |o| {
                    o.copy_of = Some(String::new());
                    o.default_copy = false;
                });
            }
        });
    }

    /// Make `id` the copy its entry plays and installs (when no other copy
    /// is installed instead).
    pub fn set_default_copy(&self, id: &GameId, group: &[GameId]) {
        let key = id.key();
        self.update(Some(id), |d| {
            for other in group {
                let k = other.key();
                edit_overrides(d, &k, |o| o.default_copy = k == key);
            }
        });
    }

    /// Make a game's playtime `total` seconds, or with `None` what Irori
    /// counted ([`UserData::set_playtime`]). Hold the sync's playtime guard
    /// around it (`Backend::set_playtime`).
    pub fn set_playtime(&self, id: &GameId, total: Option<u64>) {
        let key = id.key();
        self.update(Some(id), |d| d.set_playtime(&key, total));
    }

    /// Record a session start: recent list and first/last played.
    pub fn record_launch(&self, id: &GameId, max_recent: usize) {
        let now = util::now_rfc3339();
        let copy_keys = self.keys_with_copies(std::slice::from_ref(id));
        self.update(Some(id), |d| {
            let key = id.key();
            for k in &copy_keys {
                d.recent_dismissed.remove(k);
            }
            d.recent.retain(|k| k != &key);
            d.recent.insert(0, key.clone());
            d.recent.truncate(max_recent.max(1) * 4);
            let rec = d.playtime.entry(key).or_default();
            rec.last_played = Some(now.clone());
            rec.first_played.get_or_insert(now);
        });
    }

    /// Add a finished session's length.
    pub fn record_session(&self, id: &GameId, seconds: u64) {
        self.update(Some(id), |d| {
            let rec = d.playtime.entry(id.key()).or_default();
            let total = rec.extra_seconds + seconds;
            rec.total_minutes += total / 60;
            rec.extra_seconds = total % 60;
        });
    }

    /// Take a store's own playtime totals (minutes by app name) into account:
    /// each game keeps the larger of Irori's total and the store's, so time
    /// played in the store's launcher shows here and nothing is counted
    /// twice. Writes only when a total grew.
    ///
    /// Only the store's games count (see [`split_store_playtime`]); records
    /// an earlier sync kept for its DLC are removed.
    pub fn merge_store_playtime(
        &self,
        runner: irori_core::Runner,
        games: &[Arc<GameInfo>],
        totals: &std::collections::HashMap<String, u64>,
    ) -> usize {
        let (totals, dlc) = split_store_playtime(games, totals);
        let data = self.snapshot();
        let grown = grown_totals(&data, runner.clone(), &totals);
        let stale: Vec<String> = dlc
            .iter()
            .map(|app| GameId::new(runner.clone(), app.as_str()).key())
            .filter(|key| data.playtime.contains_key(key))
            .collect();
        if !grown.is_empty() || !stale.is_empty() {
            self.update(None, |d| {
                for (key, minutes) in &grown {
                    let adjust = d.playtime_adjust.get(key).copied().unwrap_or(0);
                    let record = d.playtime.entry(key.clone()).or_default();
                    set_record_seconds(record, adjusted(minutes * 60, adjust));
                }
                for key in &stale {
                    d.playtime.remove(key);
                    d.playtime_adjust.remove(key);
                }
            });
        }
        grown.len()
    }

    /// Take a store's own last-played times (RFC 3339 by app name) into
    /// account: each game keeps the later of Irori's last session and the
    /// store's, so a game played outside Irori sorts as recently played and
    /// re-enters Recent if previously dismissed. Only the store's games (not
    /// DLC) count. Writes only when a time moved forward; returns how many did.
    pub fn merge_store_last_played(
        &self,
        runner: irori_core::Runner,
        games: &[Arc<GameInfo>],
        times: &std::collections::HashMap<String, String>,
    ) -> usize {
        let later = later_last_played(&self.snapshot(), runner, games, times);
        if !later.is_empty() {
            let undismiss = with_copies(
                &self.copies.read(),
                later.iter().map(|(key, _)| key.clone()),
            );
            self.update(None, |d| {
                for key in &undismiss {
                    d.recent_dismissed.remove(key);
                }
                for (key, at) in &later {
                    let rec = d.playtime.entry(key.clone()).or_default();
                    rec.last_played = Some(at.clone());
                    rec.first_played.get_or_insert_with(|| at.clone());
                }
            });
        }
        later.len()
    }

    /// Note games appearing for the first time and follow the hidden flags
    /// stores report, writing only when something changed.
    /// Synchronise `first_seen` and store-hidden flags with `games`, returning
    /// `(newly_seen_keys, had_existing_first_seen)`.
    pub fn sync_library(&self, games: &[Arc<GameInfo>]) -> (Vec<String>, bool) {
        let snap = self.snapshot();
        let had_existing = !snap.first_seen.is_empty();
        let plan = LibrarySync::plan(&snap, games);
        if plan.is_empty() {
            return (Vec::new(), had_existing);
        }
        let new_keys = plan.new.clone();
        let now = util::now_rfc3339();
        self.update(None, |d| plan.apply(d, &now));
        (new_keys, had_existing)
    }

    /// Move what the user keeps about `from` to `to` ([`UserData::carry_over`]).
    pub fn carry_over(&self, from: &GameId, to: &GameId) {
        let (from_key, to_key) = (from.key(), to.key());
        self.update(Some(to), |d| d.carry_over(&from_key, &to_key));
    }

    /// Forget everything about a game except playtime (uninstall).
    pub fn forget(&self, id: &GameId) {
        self.update(Some(id), |d| {
            let key = id.key();
            d.recent.retain(|k| k != &key);
        });
    }
}
