//! One-time rewrite of per-game settings written before variables, wrappers
//! and programs merged with the defaults (`irori_settings_schema::merged_lists`).
//!
//! Such a list replaced the defaults' whole, so a default entry it left out
//! was out for that game. Read with the merge it would come back, changing
//! what the game starts with. Each such list gets removals of the default
//! entries it left out, so every game reads exactly what it read before. The
//! rewrite runs once, when settings load, and is recorded in
//! `state/migrations.json`; backups written before the merge are rewritten
//! the same way when restored.

use std::path::Path;

use irori_core_io::json_store;
use irori_settings_schema::merged_lists::{MERGED_LISTS, from_whole_list};
use irori_settings_schema::{GameSettings, GameSettingsOverrides};
use serde::{Deserialize, Serialize};

/// Migrations already done in this config folder.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Done {
    merged_game_lists: bool,
    /// Migrations a newer Irori recorded, kept as they are.
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

/// Rewrite the game settings under `games` (`<runner>/<app>.json`) for the
/// merge, against `defaults`, unless `record` says it was done.
pub(crate) fn migrate_game_lists(games: &Path, record: &Path, defaults: &GameSettings) {
    let mut done: Done = json_store::read_or_default(record);
    if done.merged_game_lists {
        return;
    }
    let mut failed = false;
    for runner in std::fs::read_dir(games).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(runner.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = file.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Ok(Some(mut overrides)) = json_store::read::<GameSettingsOverrides>(&path) else {
                continue;
            };
            if keep_whole_lists(&mut overrides, defaults)
                && let Err(e) = json_store::write(&path, &overrides)
            {
                tracing::error!("keeping the lists of {}: {e:#}", path.display());
                failed = true;
            }
        }
    }
    // A file that couldn't be written is tried again at the next start.
    if !failed {
        done.merged_game_lists = true;
        if let Err(e) = json_store::write(record, &done) {
            tracing::error!("recording the settings migration: {e:#}");
        }
    }
}

/// Rewrite the lists of `overrides`, written when they replaced the
/// defaults' whole, so that merged over `defaults` they read the same.
/// Returns whether anything changed.
pub fn keep_whole_lists(overrides: &mut GameSettingsOverrides, defaults: &GameSettings) -> bool {
    let base = serde_json::to_value(defaults).unwrap_or_default();
    let mut changed = false;
    for (key, field) in MERGED_LISTS {
        let Some(old) = overrides.0.get(*key) else {
            continue;
        };
        if let Some(kept) = from_whole_list(base.get(*key), old, field) {
            overrides.set(key, kept);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
#[path = "settings_migration_tests.rs"]
mod tests;
