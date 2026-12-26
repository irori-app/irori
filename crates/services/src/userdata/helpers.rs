//! Pure mutation and sync-planning helpers for [`super::UserData`].

use std::collections::BTreeSet;
use std::sync::Arc;

use irori_core::{GameInfo, util};

use super::{MAX_RATING, UserData};
use crate::play_status::{self, PlayStatus, PlayStatusRecord, StatusChange};
use crate::smart_categories::{CategoryLook, CategoryRef};

/// Set (or clear) the play status of `keys`, dated `now`. A game already
/// in that status keeps the date it got it; every real change is added to
/// its history.
pub(super) fn apply_play_status(
    d: &mut UserData,
    keys: &[String],
    status: Option<PlayStatus>,
    now: &str,
) {
    for key in keys {
        if d.play_status(key) == status {
            continue;
        }
        match status {
            Some(status) => {
                d.play_status.insert(
                    key.clone(),
                    PlayStatusRecord {
                        status,
                        since: now.to_string(),
                    },
                );
            }
            None => {
                d.play_status.remove(key);
            }
        }
        play_status::record(
            d.status_history.entry(key.clone()).or_default(),
            StatusChange {
                at: now.to_string(),
                status,
            },
        );
    }
}

/// Which of a store's playtime totals name games, and which stored records
/// name DLC instead. Epic reports playtime per DLC as well, each repeating
/// the base game's time; counted as games they doubled the totals and showed
/// up under raw app names. Totals for app names the store does not list are
/// dropped too, as nothing in the library could show them.
pub(super) fn split_store_playtime(
    games: &[Arc<GameInfo>],
    totals: &std::collections::HashMap<String, u64>,
) -> (std::collections::HashMap<String, u64>, BTreeSet<String>) {
    let playable: BTreeSet<&str> = games
        .iter()
        .filter(|g| !g.is_dlc)
        .map(|g| g.app_name.as_str())
        .collect();
    let dlc = games
        .iter()
        .flat_map(|g| {
            g.dlcs
                .iter()
                .map(|d| d.app_name.as_str())
                .chain(g.is_dlc.then_some(g.app_name.as_str()))
        })
        .filter(|app| !playable.contains(app))
        .map(str::to_string)
        .collect();
    let totals = totals
        .iter()
        .filter(|(app, _)| playable.contains(app.as_str()))
        .map(|(app, minutes)| (app.clone(), *minutes))
        .collect();
    (totals, dlc)
}

/// Store totals larger than Irori's, by game key.
pub(super) fn grown_totals(
    data: &UserData,
    runner: irori_core::Runner,
    totals: &std::collections::HashMap<String, u64>,
) -> Vec<(String, u64)> {
    totals
        .iter()
        .filter_map(|(app, minutes)| {
            let key = irori_core::GameKey::from_parts(&runner, app);
            (*minutes > data.counted_seconds(key.as_str()) / 60)
                .then(|| (key.as_str().to_string(), *minutes))
        })
        .collect()
}

/// The store's last-played times that are later than Irori's, for the
/// store's games, as `(key, RFC 3339)` in Irori's own spelling.
pub(super) fn later_last_played(
    data: &UserData,
    runner: irori_core::Runner,
    games: &[Arc<GameInfo>],
    times: &std::collections::HashMap<String, String>,
) -> Vec<(String, String)> {
    let playable: BTreeSet<&str> = games
        .iter()
        .filter(|g| !g.is_dlc)
        .map(|g| g.app_name.as_str())
        .collect();
    let mut later: Vec<(String, String)> = times
        .iter()
        .filter(|(app, _)| playable.contains(app.as_str()))
        .filter_map(|(app, at)| {
            let secs = util::parse_rfc3339(at)?;
            let key = irori_core::GameKey::from_parts(&runner, app);
            let known = data
                .playtime
                .get(key.as_str())
                .and_then(|r| r.last_played.as_deref())
                .and_then(util::parse_rfc3339);
            (known.is_none_or(|k| secs > k))
                .then(|| util::rfc3339_from_unix(secs).map(|at| (key.as_str().to_string(), at)))
                .flatten()
        })
        .collect();
    later.sort();
    later
}

/// Rename manual category `from` to `to`, merging into `to` when it exists,
/// and follow it in its look and in smart categories' rules.
pub(super) fn rename_category(d: &mut UserData, from: &str, to: &str) {
    let Some(set) = d.categories.remove(from) else {
        return;
    };
    d.categories.entry(to.to_string()).or_default().extend(set);
    if let Some(look) = d.category_looks.remove(from) {
        d.category_looks.entry(to.to_string()).or_insert(look);
    }
    for smart in d.smart_categories.values_mut() {
        smart.rename_category(from, to);
    }
}

/// Set a category's look; false when it doesn't exist or nothing changed.
pub(super) fn set_look(d: &mut UserData, category: &CategoryRef, look: CategoryLook) -> bool {
    match category {
        CategoryRef::Manual(name) => {
            if !d.categories.contains_key(name) || d.category_look(category) == look {
                return false;
            }
            if look.is_empty() {
                d.category_looks.remove(name);
            } else {
                d.category_looks.insert(name.clone(), look);
            }
            true
        }
        CategoryRef::Smart(id) => match d.smart_categories.get_mut(id) {
            Some(smart) if smart.look != look => {
                *smart = smart.with_look(look);
                true
            }
            _ => false,
        },
    }
}

/// Put `keys` in `set` (`on`) or take them out.
pub(super) fn toggle(set: &mut BTreeSet<String>, keys: &[String], on: bool) {
    for key in keys {
        if on {
            set.insert(key.clone());
        } else {
            set.remove(key);
        }
    }
}

pub(super) fn rate(d: &mut UserData, key: String, stars: Option<u8>) {
    match stars.filter(|s| *s > 0) {
        Some(s) => {
            d.ratings.insert(key, s.min(MAX_RATING));
        }
        None => {
            d.ratings.remove(&key);
        }
    }
}

/// What [`UserDataService::sync_library`] changes, worked out from the
/// current data and library.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct LibrarySync {
    /// Keys seen for the first time.
    pub(super) new: Vec<String>,
    /// Hidden on the store and not yet followed here.
    pub(super) hide: Vec<String>,
    /// Hidden here because of the store, which no longer hides them.
    pub(super) unhide: Vec<String>,
}

impl LibrarySync {
    pub(super) fn plan(data: &UserData, games: &[Arc<GameInfo>]) -> Self {
        let mut plan = Self::default();
        for g in games {
            let key = g.key_str();
            let k = key.as_str();
            if !data.first_seen.contains_key(k) {
                plan.new.push(k.to_string());
            }
            if g.store_hidden {
                // Hidden here already (by the user or earlier): nothing to do.
                if !data.store_hidden_imported.contains(k) && !data.hidden.contains(k) {
                    plan.hide.push(k.to_string());
                }
            } else if data.store_hidden_imported.contains(k) {
                plan.unhide.push(k.to_string());
            }
        }
        plan
    }

    pub(super) fn is_empty(&self) -> bool {
        self.new.is_empty() && self.hide.is_empty() && self.unhide.is_empty()
    }

    pub(super) fn apply(&self, d: &mut UserData, now: &str) {
        for key in &self.new {
            d.first_seen.insert(key.clone(), now.to_string());
        }
        for key in &self.hide {
            d.hidden.insert(key.clone());
            d.store_hidden_imported.insert(key.clone());
        }
        for key in &self.unhide {
            // Only games still hidden: one the user unhid here stays unhidden.
            d.hidden.remove(key);
            d.store_hidden_imported.remove(key);
        }
    }
}

pub(super) fn exclude_smart_game(d: &mut UserData, smart_id: &str, game_key: &str) -> bool {
    if game_key.is_empty() {
        return false;
    }
    d.smart_categories
        .get_mut(smart_id)
        .filter(|c| !c.is_unreadable())
        .is_some_and(|c| {
            let removed_in = c.included_games.remove(game_key);
            let added_out = c.excluded_games.insert(game_key.to_owned());
            removed_in || added_out
        })
}

pub(super) fn restore_smart_game(d: &mut UserData, smart_id: &str, game_key: &str) -> bool {
    d.smart_categories
        .get_mut(smart_id)
        .filter(|c| !c.is_unreadable())
        .is_some_and(|c| c.excluded_games.remove(game_key))
}

pub(super) fn add_smart_games(
    d: &mut UserData,
    smart_id: &str,
    plans: &[(String, Vec<String>, bool)],
) -> bool {
    let Some(cat) = d
        .smart_categories
        .get_mut(smart_id)
        .filter(|c| !c.is_unreadable())
    else {
        return false;
    };
    let mut changed = false;
    for (primary_key, copy_keys, pin_manually) in plans {
        if primary_key.is_empty() {
            continue;
        }
        for key in copy_keys {
            changed |= cat.excluded_games.remove(key);
        }
        if *pin_manually {
            changed |= cat.included_games.insert(primary_key.clone());
        }
    }
    changed
}

pub(super) fn remove_smart_games(
    d: &mut UserData,
    smart_id: &str,
    plans: &[(String, Vec<String>, bool)],
) -> bool {
    let Some(cat) = d
        .smart_categories
        .get_mut(smart_id)
        .filter(|c| !c.is_unreadable())
    else {
        return false;
    };
    let mut changed = false;
    for (primary_key, copy_keys, exclude_rule_match) in plans {
        if primary_key.is_empty() {
            continue;
        }
        for key in copy_keys {
            changed |= cat.included_games.remove(key);
        }
        if *exclude_rule_match {
            changed |= cat.excluded_games.insert(primary_key.clone());
        }
    }
    changed
}
