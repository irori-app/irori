//! Launcher-owned per-user library data: favourites, hidden games, recently
//! played, custom categories (manual and smart, with their pins and
//! colours), playtime, play statuses, backlog goals, title/art overrides and
//! the play journal.
//!
//! A game owned on several stores is one library entry, but each copy keeps
//! its own values. Favourite, hidden, play status and rating describe the
//! game rather than the copy, so setting one writes every copy of the entry
//! (`UserDataService::set_copy_groups`), and combining copies shares the
//! values they had (`UserData::share_between`): whichever copy is the
//! default shows the same. Categories, playtime, journal notes and
//! overrides stay per copy.

use std::collections::{BTreeMap, BTreeSet};

mod auto_play;
mod helpers;
mod service;
pub use auto_play::AutoPlayRevert;
use helpers::apply_play_status;
#[cfg(test)]
use helpers::*;
pub use service::UserDataService;
#[cfg(test)]
use service::with_copies;

/// Merge carried-over playtime from `old` into `new` (summing durations and play counts,
/// keeping the widest first/last played span).
pub fn carry_over_playtime(new: &mut PlaytimeRecord, old: PlaytimeRecord) {
    let seconds = new.extra_seconds + old.extra_seconds;
    new.total_minutes += old.total_minutes + seconds / 60;
    new.extra_seconds = seconds % 60;
    new.last_played = new.last_played.take().max(old.last_played);
    new.first_played = match (new.first_played.take(), old.first_played) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    new.play_count = match (new.play_count, old.play_count) {
        (Some(a), Some(b)) => Some(a.saturating_add(b)),
        (a, b) => a.or(b),
    };
}

/// Merge a backup's playtime fields into `c` at `seconds` (widest first/last span and max play count).
pub fn merge_backup_playtime_record(c: &mut PlaytimeRecord, b: &PlaytimeRecord, seconds: u64) {
    c.total_minutes = seconds / 60;
    c.extra_seconds = seconds % 60;
    c.last_played = c.last_played.clone().max(b.last_played.clone());
    c.first_played = match (c.first_played.take(), b.first_played.clone()) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    };
    c.play_count = c.play_count.max(b.play_count);
}

pub fn grown_play_counts(
    data: &UserData,
    runner: irori_core::Runner,
    games: &[std::sync::Arc<irori_core::GameInfo>],
    counts: &std::collections::HashMap<String, u32>,
) -> Vec<(String, u32)> {
    let dlc: std::collections::HashSet<&str> = games
        .iter()
        .filter(|g| g.is_dlc)
        .map(|g| g.app_name.as_str())
        .collect();
    let mut updates: Vec<(String, u32)> = Vec::new();
    for (app, &count) in counts {
        if count == 0 || dlc.contains(app.as_str()) {
            continue;
        }
        let key = GameId::new(runner.clone(), app.as_str()).key();
        let current = data
            .playtime
            .get(&key)
            .and_then(|r| r.play_count)
            .unwrap_or(0);
        if count > current {
            updates.push((key, count));
        }
    }
    updates
}

pub fn apply_play_count_updates(data: &mut UserData, updates: &[(String, u32)]) {
    for (key, count) in updates {
        let rec = data.playtime.entry(key.clone()).or_default();
        rec.play_count = Some(rec.play_count.unwrap_or(0).max(*count));
    }
}

impl UserDataService {
    /// Take a store's play counts (launches reported by the store, by app name)
    /// into account, keeping the larger count per game and ignoring DLC.
    /// Writes only when at least one count grew; returns how many did.
    pub fn merge_store_play_count(
        &self,
        runner: irori_core::Runner,
        games: &[std::sync::Arc<irori_core::GameInfo>],
        counts: &std::collections::HashMap<String, u32>,
    ) -> usize {
        let data = self.snapshot();
        let updates = grown_play_counts(&data, runner, games, counts);
        if !updates.is_empty() {
            self.update(None, |d| apply_play_count_updates(d, &updates));
        }
        updates.len()
    }
}

use irori_core::game::{GameOverrides, PlaytimeRecord};
use irori_core::{GameId, util};
use serde::{Deserialize, Serialize};

use crate::journal::{self, Journal, JournalEntry, LeftOff, LegacyJournal};
use crate::play_status::{self, EffectiveStatus, PlayStatus, PlayStatusRecord, StatusHistory};
use crate::smart_categories::{CategoryLook, CategoryRef, SmartCategory};

/// Persisted shape. Game keys are `GameId::key()` strings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UserData {
    pub favourites: BTreeSet<String>,
    pub hidden: BTreeSet<String>,
    /// Most recent first.
    pub recent: Vec<String>,
    /// Games the user explicitly removed from Recent / Continue playing so the
    /// `playtime` fallback does not put them back until they are launched again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub recent_dismissed: BTreeSet<String>,
    /// Individual games explicitly pinned to the sidebar, in user-pinned order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_games: Vec<String>,
    /// Category name → game keys.
    pub categories: BTreeMap<String, BTreeSet<String>>,
    pub playtime: BTreeMap<String, PlaytimeRecord>,
    pub overrides: BTreeMap<String, GameOverrides>,
    /// RFC 3339 time each game first appeared in the library: its "date
    /// added" where the store does not say when the account got it.
    pub first_seen: BTreeMap<String, String>,
    /// Games hidden because they are hidden on the store's website. Each is
    /// hidden once; unhiding it here sticks, and unhiding it on the store
    /// unhides it here.
    pub store_hidden_imported: BTreeSet<String>,
    /// The play status the user set per game, with when they set it.
    pub play_status: BTreeMap<String, PlayStatusRecord>,
    /// Every real change of each game's play status, oldest first.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub status_history: StatusHistory,
    /// How many games the user means to beat, by calendar year.
    pub backlog_goals: BTreeMap<i32, u32>,
    /// The user's own rating of each game, from 1 to 5 stars. Unrated games
    /// have no entry.
    #[serde(default)]
    pub ratings: BTreeMap<String, u8>,
    /// The user's notes, per game and day, several a day.
    #[serde(default, rename = "journal_notes")]
    pub journal: Journal,
    /// Where the user left off in each game.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub left_off: BTreeMap<String, LeftOff>,
    /// Notes as Irori kept them before several a day (one per game and
    /// day): read from older files (and from files an older Irori rewrote
    /// or edited) and moved into `journal` on load, and written beside
    /// `journal_notes` as their mirror so an older Irori keeps every note.
    #[serde(
        default,
        rename = "journal",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub legacy_journal: LegacyJournal,
    /// Categories filled from rules, by id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub smart_categories: BTreeMap<String, SmartCategory>,
    /// Pin and colour of manual categories, by name. Smart categories keep
    /// theirs in themselves.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub category_looks: BTreeMap<String, CategoryLook>,
    /// Seconds the user added to (or, negative, took from) a game's
    /// playtime ("Edit time played"), by game key. Its `playtime` record
    /// already includes them; what was counted (sessions, store totals) is
    /// the record without them ([`UserData::counted_seconds`]), which is
    /// what store totals and other computers' time are compared with, so an
    /// edit is never counted twice.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub playtime_adjust: BTreeMap<String, i64>,
    /// Genres and companies renamed, merged or removed across the library
    /// ("Manage genres and companies…").
    #[serde(
        default,
        skip_serializing_if = "crate::field_rules::FieldRules::is_empty"
    )]
    pub field_rules: crate::field_rules::FieldRules,
    /// Non-installed games the user explicitly follows in News.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub news_followed: BTreeSet<String>,
    /// Games the user muted from the unified News feed.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub news_muted: BTreeSet<String>,
    /// Store games the user removed from the library, by game key. Each
    /// copy has its own entry, so removing the Steam copy of a game keeps
    /// its GOG copy (`irori_services_backups::removed_games`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, RemovedGame>,
}

/// A store game removed from the library.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemovedGame {
    /// Its title when it was removed, shown while its store is signed out
    /// or the removal came from another computer.
    pub title: String,
    /// RFC 3339 time it was removed.
    #[serde(alias = "removedAt")]
    pub removed_at: String,
}

/// A playtime record's length in seconds.
pub fn record_seconds(r: &PlaytimeRecord) -> u64 {
    r.total_minutes * 60 + r.extra_seconds
}

impl UserData {
    /// Whether `key` is hidden globally or marked `hide_from_home` in overrides.
    pub fn is_hidden_from_home(&self, key: &str) -> bool {
        self.hidden.contains(key) || self.overrides.get(key).is_some_and(|o| o.hide_from_home)
    }
}

/// Set a record's length to `seconds`.
fn set_record_seconds(r: &mut PlaytimeRecord, seconds: u64) {
    r.total_minutes = seconds / 60;
    r.extra_seconds = seconds % 60;
}

/// `counted` seconds with the user's `adjust` applied, never below zero.
pub fn adjusted(counted: u64, adjust: i64) -> u64 {
    (counted as i64).saturating_add(adjust).max(0) as u64
}

/// Store `o` as the overrides of `key`, or none when it is empty.
fn put_overrides(d: &mut UserData, key: &str, o: GameOverrides) {
    if o.is_empty() {
        d.overrides.remove(key);
    } else {
        d.overrides.insert(key.to_string(), o);
    }
}

/// Change the overrides of `key` in place.
fn edit_overrides(d: &mut UserData, key: &str, f: impl FnOnce(&mut GameOverrides)) {
    let mut o = d.overrides.get(key).cloned().unwrap_or_default();
    f(&mut o);
    put_overrides(d, key, o);
}

/// Most stars a game can be rated.
pub const MAX_RATING: u8 = 5;

/// The favourite, hidden, category, play-status and override values some games
/// had, to put back exactly when a bulk edit is undone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BulkSnapshot {
    keys: Vec<String>,
    favourites: BTreeSet<String>,
    hidden: BTreeSet<String>,
    /// Every category that existed, with which of the games were in it.
    categories: BTreeMap<String, BTreeSet<String>>,
    /// Every smart category's manual inclusions among `keys`.
    smart_included: BTreeMap<String, BTreeSet<String>>,
    /// Every smart category's manual exclusions among `keys`.
    smart_excluded: BTreeMap<String, BTreeSet<String>>,
    play_status: BTreeMap<String, PlayStatusRecord>,
    status_history: StatusHistory,
    /// Per-game metadata and art overrides among `keys`.
    overrides: BTreeMap<String, GameOverrides>,
}

impl BulkSnapshot {
    /// How many games it covers.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn first_game_id(&self) -> Option<GameId> {
        self.keys.iter().find_map(|key| {
            let (runner, app) = key.split_once(':')?;
            Some(GameId::new(irori_core::Runner::from_id(runner)?, app))
        })
    }
}

impl UserData {
    /// Recently played game keys, newest first: merges Irori's launch history
    /// with recorded playtime `last_played` timestamps (including synced store
    /// activity such as Steam, itch, PSN, and launchers), sorted chronologically
    /// with launch order as tie-breaker. Games explicitly removed by the user
    /// stay out until launched again or a newer `last_played` timestamp arrives.
    pub fn recent_keys(&self) -> Vec<String> {
        let mut recent_pos: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::with_capacity(self.recent.len());
        for (idx, key) in self.recent.iter().enumerate() {
            recent_pos.entry(key.as_str()).or_insert(idx);
        }

        let mut seen: std::collections::HashSet<&str> =
            std::collections::HashSet::with_capacity(self.recent.len() + self.playtime.len());
        let mut entries: Vec<(&str, Option<i64>, Option<usize>)> = Vec::new();

        for key in self.recent.iter().map(String::as_str).chain(
            self.playtime
                .iter()
                .filter(|(_, r)| r.last_played.is_some())
                .map(|(k, _)| k.as_str()),
        ) {
            if self.recent_dismissed.contains(key) || !seen.insert(key) {
                continue;
            }
            let last_secs = self
                .playtime
                .get(key)
                .and_then(|r| r.last_played.as_deref())
                .and_then(util::parse_rfc3339);
            entries.push((key, last_secs, recent_pos.get(key).copied()));
        }

        irori_core::util::sort_by(&mut entries, |a, b| {
            match (a.1, b.1) {
                (Some(ta), Some(tb)) => tb.cmp(&ta),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }
            .then_with(|| match (a.2, b.2) {
                (Some(pa), Some(pb)) => pa.cmp(&pb),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| a.0.cmp(b.0))
        });

        entries.into_iter().map(|(k, _, _)| k.to_string()).collect()
    }

    /// Whether `id` (or any of its store `copies`) is pinned to the sidebar.
    pub fn is_game_pinned(&self, id: &GameId, copies: &[GameId]) -> bool {
        if copies.is_empty() {
            let key = id.key();
            self.pinned_games.iter().any(|k| k == &key)
        } else {
            copies.iter().any(|copy| {
                let key = copy.key();
                self.pinned_games.iter().any(|k| k == &key)
            })
        }
    }

    /// Move the pinned game matching `from_keys` to the slot of the pinned game
    /// matching `to_keys`. Returns `true` when the order changed.
    pub fn move_pinned_game(&mut self, from_keys: &[String], to_keys: &[String]) -> bool {
        if from_keys.iter().any(|k| to_keys.contains(k)) {
            return false;
        }
        let Some(from_ix) = self.pinned_games.iter().position(|k| from_keys.contains(k)) else {
            return false;
        };
        let Some(to_ix) = self.pinned_games.iter().position(|k| to_keys.contains(k)) else {
            return false;
        };
        if from_ix == to_ix {
            return false;
        }
        let moved = self.pinned_games.remove(from_ix);
        self.pinned_games.insert(to_ix, moved);
        true
    }

    /// Move what the user keeps about the game `from` to the game `to`, for
    /// one game that now has another library entry (a ROM played as a PC
    /// game): favourite, hidden, recents, categories, playtime, title and
    /// art, date added, play status, rating and journal. What `to` already
    /// has wins; playtime adds up. Copy links stay with `from`, as they
    /// name the entries the user combined.
    pub fn carry_over(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        for set in [
            &mut self.favourites,
            &mut self.hidden,
            &mut self.recent_dismissed,
            &mut self.news_followed,
            &mut self.news_muted,
        ] {
            if set.remove(from) {
                set.insert(to.to_string());
            }
        }
        if self.recent.iter().any(|k| k == from) {
            self.recent.retain(|k| k != to);
            if let Some(at) = self.recent.iter().position(|k| k == from) {
                self.recent[at] = to.to_string();
            }
        }
        if self.pinned_games.iter().any(|k| k == from) {
            self.pinned_games.retain(|k| k != to);
            if let Some(at) = self.pinned_games.iter().position(|k| k == from) {
                self.pinned_games[at] = to.to_string();
            }
        }
        for games in self.categories.values_mut() {
            if games.remove(from) {
                games.insert(to.to_string());
            }
        }
        if let Some(adjust) = self.playtime_adjust.remove(from) {
            *self.playtime_adjust.entry(to.to_string()).or_default() += adjust;
        }
        if let Some(old) = self.playtime.remove(from) {
            let new = self.playtime.entry(to.to_string()).or_default();
            carry_over_playtime(new, old);
        }
        if let Some(mut o) = self.overrides.remove(from) {
            o.copy_of = None;
            o.default_copy = Default::default();
            if !self.overrides.contains_key(to) && o != GameOverrides::default() {
                self.overrides.insert(to.to_string(), o);
            }
        }
        fn take<V>(map: &mut BTreeMap<String, V>, from: &str, to: &str) {
            if let Some(v) = map.remove(from)
                && !map.contains_key(to)
            {
                map.insert(to.to_string(), v);
            }
        }
        take(&mut self.first_seen, from, to);
        take(&mut self.play_status, from, to);
        if let Some(changes) = self.status_history.remove(from) {
            let from_history = StatusHistory::from([(to.to_string(), changes)]);
            play_status::merge_history(&mut self.status_history, &from_history);
        }
        take(&mut self.ratings, from, to);
        take(&mut self.left_off, from, to);
        journal::carry_over(&mut self.journal, from, to);
    }

    /// Bring data written by older versions into today's shape: the
    /// one-note-a-day journal becomes whole-day notes, and a day an older
    /// Irori edited is kept beside the notes ([`journal::read`]). The
    /// older key then holds the mirror of the notes again.
    pub fn migrate(&mut self) {
        let legacy = std::mem::take(&mut self.legacy_journal);
        let notes = std::mem::take(&mut self.journal);
        self.journal = journal::read(notes, legacy);
        self.legacy_journal = journal::mirror(&self.journal);
    }

    /// Give every copy in `keys` (the copies of one entry, the default
    /// first) the same favourite, hidden flag, play status and rating: any
    /// copy's favourite or hidden flag, the status set last, the first
    /// rating.
    pub(crate) fn share_between(&mut self, keys: &[String]) {
        for set in [
            &mut self.favourites,
            &mut self.hidden,
            &mut self.news_followed,
            &mut self.news_muted,
        ] {
            if keys.iter().any(|k| set.contains(k)) {
                set.extend(keys.iter().cloned());
            }
        }
        let latest = keys
            .iter()
            .filter_map(|k| self.play_status.get(k))
            .max_by_key(|r| util::parse_rfc3339(&r.since).unwrap_or(i64::MIN))
            .cloned();
        if let Some(record) = latest {
            for key in keys {
                self.play_status.insert(key.clone(), record.clone());
            }
        }
        if let Some(stars) = keys.iter().find_map(|k| self.ratings.get(k).copied()) {
            for key in keys {
                self.ratings.insert(key.clone(), stars);
            }
        }
    }

    /// The time Irori counted for a game (sessions, store totals, other
    /// computers'), without the user's own edit.
    pub fn counted_seconds(&self, key: &str) -> u64 {
        let total = self.playtime.get(key).map_or(0, record_seconds);
        let adjust = self.playtime_adjust.get(key).copied().unwrap_or(0);
        (total as i64).saturating_sub(adjust).max(0) as u64
    }

    /// Make a game's playtime `total` seconds ("Edit time played"), or with
    /// `None` what was counted again. Sessions played later add to it.
    pub fn set_playtime(&mut self, key: &str, total: Option<u64>) {
        let counted = self.counted_seconds(key);
        let adjust = total.map_or(0, |t| t as i64 - counted as i64);
        if adjust == 0 {
            self.playtime_adjust.remove(key);
        } else {
            self.playtime_adjust.insert(key.to_string(), adjust);
        }
        let seconds = adjusted(counted, adjust);
        match self.playtime.get_mut(key) {
            Some(record) => set_record_seconds(record, seconds),
            None if seconds > 0 => {
                let mut record = PlaytimeRecord::default();
                set_record_seconds(&mut record, seconds);
                self.playtime.insert(key.to_string(), record);
            }
            None => {}
        }
    }

    /// The status the user set for a game, if any.
    pub fn play_status(&self, key: &str) -> Option<PlayStatus> {
        self.play_status.get(key).map(|r| r.status)
    }

    /// The status filters and stats group a game under (see
    /// [`EffectiveStatus`]).
    pub fn effective_status(&self, key: &str) -> EffectiveStatus {
        match self.play_status(key) {
            Some(status) => status.into(),
            None if self
                .playtime
                .get(key)
                .is_some_and(|r| r.total_minutes > 0 || r.last_played.is_some()) =>
            {
                EffectiveStatus::Played
            }
            None => EffectiveStatus::NotPlayed,
        }
    }

    /// The name of a category of either kind, while it exists.
    pub fn category_name(&self, category: &CategoryRef) -> Option<&str> {
        match category {
            CategoryRef::Manual(name) => {
                self.categories.get_key_value(name).map(|(n, _)| n.as_str())
            }
            CategoryRef::Smart(id) => self.smart_categories.get(id).map(|c| c.name.as_str()),
        }
    }

    /// The pin and colour of a category of either kind.
    pub fn category_look(&self, category: &CategoryRef) -> CategoryLook {
        match category {
            CategoryRef::Manual(name) => self.category_looks.get(name).cloned(),
            CategoryRef::Smart(id) => self.smart_categories.get(id).map(|c| c.look.clone()),
        }
        .unwrap_or_default()
    }

    /// Every category of both kinds with its name: pinned ones first, then
    /// by name (ignoring case), the kinds mixed.
    pub fn categories_in_order(&self) -> Vec<(CategoryRef, String)> {
        let mut all: Vec<(CategoryRef, String)> = self
            .categories
            .keys()
            .map(|n| (CategoryRef::Manual(n.clone()), n.clone()))
            .chain(
                self.smart_categories
                    .iter()
                    .map(|(id, c)| (CategoryRef::Smart(id.clone()), c.name.clone())),
            )
            .collect();
        irori_core::util::sort_by_cached_key(&mut all, |(r, name)| {
            (
                !self.category_look(r).pinned,
                name.to_lowercase(),
                r.clone(),
            )
        });
        all
    }

    /// The user's notes on a game for one day, in the day's order.
    pub fn journal_day(&self, key: &str, day: chrono::NaiveDate) -> &[JournalEntry] {
        self.journal
            .get(key)
            .and_then(|days| days.get(&day))
            .map_or(&[], Vec::as_slice)
    }

    /// One note of a game, with its day.
    pub fn journal_note(&self, key: &str, id: &str) -> Option<(chrono::NaiveDate, &JournalEntry)> {
        self.journal
            .get(key)?
            .iter()
            .find_map(|(day, notes)| notes.iter().find(|n| n.id == id).map(|n| (*day, n)))
    }
}

impl UserData {
    /// What `ids` are now, for [`UserData::restore`].
    pub fn capture(&self, ids: &[GameId]) -> BulkSnapshot {
        self.capture_keys(ids.iter().map(GameId::key).collect())
    }

    /// [`UserData::capture`] of games by key.
    fn capture_keys(&self, keys: Vec<String>) -> BulkSnapshot {
        let pick = |set: &BTreeSet<String>| -> BTreeSet<String> {
            keys.iter().filter(|k| set.contains(*k)).cloned().collect()
        };
        BulkSnapshot {
            favourites: pick(&self.favourites),
            hidden: pick(&self.hidden),
            categories: self
                .categories
                .iter()
                .map(|(name, games)| (name.clone(), pick(games)))
                .collect(),
            smart_included: self
                .smart_categories
                .iter()
                .map(|(id, cat)| (id.clone(), pick(&cat.included_games)))
                .collect(),
            smart_excluded: self
                .smart_categories
                .iter()
                .map(|(id, cat)| (id.clone(), pick(&cat.excluded_games)))
                .collect(),
            play_status: keys
                .iter()
                .filter_map(|k| Some((k.clone(), self.play_status.get(k)?.clone())))
                .collect(),
            status_history: keys
                .iter()
                .filter_map(|k| Some((k.clone(), self.status_history.get(k)?.clone())))
                .collect(),
            overrides: keys
                .iter()
                .filter_map(|k| Some((k.clone(), self.overrides.get(k)?.clone())))
                .collect(),
            keys,
        }
    }

    /// Put the captured games back as they were. Categories made since keep
    /// existing unless the restore empties them; categories deleted since
    /// stay deleted.
    pub fn restore(&mut self, snap: &BulkSnapshot) {
        let set = |set: &mut BTreeSet<String>, key: &String, on: bool| {
            if on {
                set.insert(key.clone());
            } else {
                set.remove(key);
            }
        };
        let mut emptied = Vec::new();
        for (name, games) in self.categories.iter_mut() {
            let before = snap.categories.get(name);
            let had = !games.is_empty();
            for key in &snap.keys {
                set(games, key, before.is_some_and(|b| b.contains(key)));
            }
            if before.is_none() && had && games.is_empty() {
                emptied.push(name.clone());
            }
        }
        for name in emptied {
            self.categories.remove(&name);
        }
        for (id, cat) in self.smart_categories.iter_mut() {
            if cat.is_unreadable() {
                continue;
            }
            let before_in = snap.smart_included.get(id);
            let before_out = snap.smart_excluded.get(id);
            for key in &snap.keys {
                set(
                    &mut cat.included_games,
                    key,
                    before_in.is_some_and(|b| b.contains(key)),
                );
                set(
                    &mut cat.excluded_games,
                    key,
                    before_out.is_some_and(|b| b.contains(key)),
                );
            }
        }
        for key in &snap.keys {
            set(&mut self.favourites, key, snap.favourites.contains(key));
            set(&mut self.hidden, key, snap.hidden.contains(key));
            match snap.play_status.get(key) {
                Some(record) => {
                    self.play_status.insert(key.clone(), record.clone());
                }
                None => {
                    self.play_status.remove(key);
                }
            }
            // An undone change never happened: it leaves no history.
            match snap.status_history.get(key) {
                Some(changes) => {
                    self.status_history.insert(key.clone(), changes.clone());
                }
                None => {
                    self.status_history.remove(key);
                }
            }
            match snap.overrides.get(key) {
                Some(o) => {
                    self.overrides.insert(key.clone(), o.clone());
                }
                None => {
                    self.overrides.remove(key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[test]
fn removed_titles_accept_both_timestamp_spellings() {
    for key in ["removed_at", "removedAt"] {
        let day = "2026-02-10T12:30:00Z";
        let removed: RemovedGame =
            serde_json::from_value(serde_json::json!({(key):day})).expect("valid removal");
        assert_eq!(removed.removed_at, day);
    }
}
