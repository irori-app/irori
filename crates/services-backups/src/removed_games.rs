//! Store games the user removed from the library (issue #824).
//!
//! A store keeps listing every game the account owns, so removing one means
//! remembering its key in [`irori_services::UserData::removed`]; the
//! library rebuild leaves it out unless it is installed. Removed differs
//! from hidden: hidden games stay in the library behind the Hidden filter
//! and its PIN, and hiding one copy hides them all; a removed copy is gone
//! from every view, Stats and the genre and company lists, while other
//! copies of the same game stay. The list travels with library sync and
//! backups ([`crate::sync`], [`crate::backup`]).
//!
//! Games added by hand and emulation entries have their own removal (they
//! are forgotten or excluded by their store), so only store games go here.

use irori_core::{GameId, Runner, util};
use irori_services::{Backend, RemovedGame, StoreRegistryHandle, UserData};

/// What [`RemovedGamesServiceExt::remove_from_library`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RemovalReport {
    /// Games now out of the library.
    pub removed: usize,
    /// Installed games, kept: uninstall them first.
    pub installed: usize,
    /// Games added by hand, emulation entries and games not found, kept.
    pub not_removable: usize,
}

/// A store game on the removed list, as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedEntry {
    pub id: GameId,
    /// The title it had when it was removed, so it reads right while its
    /// store is signed out.
    pub title: String,
    /// When it was removed (RFC 3339).
    pub removed_at: String,
}

/// Removing store games from the library and bringing them back.
pub trait RemovedGamesServiceExt {
    /// Take the store games `ids` out of the library, remembering each
    /// one's title, and rebuild the library so they leave every view now.
    /// Installed games, games added by hand and emulation entries stay.
    fn remove_from_library(&self, ids: &[GameId]) -> RemovalReport;
    /// Put the removed games `ids` back in the library. A game that was
    /// also hidden is unhidden, every copy of it, so it really shows again.
    /// Returns how many were on the list.
    fn restore_removed(&self, ids: &[GameId]) -> usize;
    /// The removed list, sorted by title.
    fn removed_games(&self) -> Vec<RemovedEntry>;
}

/// Whether removing `runner`'s games is this list's job.
fn is_store(runner: &Runner) -> bool {
    !matches!(
        runner,
        Runner::Sideload | Runner::Emulation | Runner::Recomp
    )
}

/// The game a removed-list key (`runner:app_name`) names.
fn id_of_key(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

/// Parse valid removed-list keys (`runner:app_name`) into [`GameId`]s.
pub fn parse_removed_keys(keys: &[impl AsRef<str>]) -> Vec<GameId> {
    keys.iter().filter_map(|k| id_of_key(k.as_ref())).collect()
}

/// Whether `user` has at least one parseable removed store game.
pub fn has_removed_games(user: &UserData) -> bool {
    user.removed.keys().any(|k| id_of_key(k).is_some())
}

/// Human-readable display name for `runner`, preferring a registered store descriptor's
/// `display_name` (needed for extension stores) and falling back to [`Runner::store_name`].
pub fn store_display_name(reg: &StoreRegistryHandle, runner: &Runner) -> String {
    reg.descriptor(runner)
        .map(|d| d.display_name)
        .unwrap_or_else(|| runner.store_name().to_string())
}

/// Build the title-sorted removed-games list directly from an in-memory [`UserData`] snapshot.
pub fn removed_entries(user: &UserData) -> Vec<RemovedEntry> {
    let mut entries: Vec<RemovedEntry> = user
        .removed
        .iter()
        .filter_map(|(key, game)| {
            let Some(id) = id_of_key(key) else {
                tracing::warn!("skipping removed game with an unknown key {key:?}");
                return None;
            };
            let title = if game.title.is_empty() {
                id.app_name.to_string()
            } else {
                game.title.clone()
            };
            let removed_at = game.removed_at.clone();
            Some(RemovedEntry {
                id,
                title,
                removed_at,
            })
        })
        .collect();
    entries.sort_by_cached_key(|e| e.title.to_lowercase());
    entries
}

impl RemovedGamesServiceExt for Backend {
    fn remove_from_library(&self, ids: &[GameId]) -> RemovalReport {
        let mut report = RemovalReport::default();
        let mut picked = Vec::new();
        for id in ids {
            let Some(game) = self.store(&id.runner).and_then(|s| s.game(&id.app_name)) else {
                report.not_removable += 1;
                continue;
            };
            if !is_store(&id.runner) || game.is_dlc {
                report.not_removable += 1;
            } else if game.is_installed {
                report.installed += 1;
            } else {
                picked.push((id.key(), game.title.clone()));
            }
        }
        if picked.is_empty() {
            return report;
        }
        report.removed = picked.len();
        let removed_at = util::now_rfc3339();
        self.userdata.update(None, |d| {
            for (key, title) in picked {
                let removed_at = removed_at.clone();
                d.removed.insert(key, RemovedGame { title, removed_at });
            }
        });
        self.rebuild_library();
        report
    }

    fn restore_removed(&self, ids: &[GameId]) -> usize {
        let keys: Vec<String> = ids.iter().map(GameId::key).collect();
        let mut restored = 0;
        self.userdata.update_if(None, |d| {
            restored = keys
                .iter()
                .filter(|k| d.removed.remove(*k).is_some())
                .count();
            restored > 0
        });
        if restored == 0 {
            return 0;
        }
        // Rebuild first: the restored copies join their entries again, so
        // the unhide below reaches every copy of each.
        self.rebuild_library();
        let library = self.library();
        let user = self.userdata.snapshot();
        let hidden = ids
            .iter()
            .flat_map(|id| library.copies_of(id).iter().chain(std::iter::once(id)))
            .any(|copy| user.hidden.contains(&copy.key()));
        if hidden {
            self.userdata.set_hidden_many(ids, false);
        }
        restored
    }

    fn removed_games(&self) -> Vec<RemovedEntry> {
        removed_entries(&self.userdata.snapshot())
    }
}

#[cfg(test)]
mod tests;
