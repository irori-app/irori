//! Store-side playtime, last-played, and play-count synchronization.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::{GameId, GameInfo, Runner, game::PlaytimeRecord};
use irori_settings_schema::DynStore;

use crate::Backend;
use crate::userdata::{UserData, UserDataService};

/// Merge carried-over playtime from `old` into `new` (summing durations and play counts,
/// keeping the widest first/last played span).
pub(crate) fn carry_over_playtime(new: &mut PlaytimeRecord, old: PlaytimeRecord) {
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

fn grown_play_counts(
    data: &UserData,
    runner: Runner,
    games: &[Arc<GameInfo>],
    counts: &HashMap<String, u32>,
) -> Vec<(String, u32)> {
    let dlc: HashSet<&str> = games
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

fn apply_play_count_updates(data: &mut UserData, updates: &[(String, u32)]) {
    for (key, count) in updates {
        let rec = data.playtime.entry(key.clone()).or_default();
        rec.play_count = Some(rec.play_count.unwrap_or(0).max(*count));
    }
}

impl UserDataService {
    /// Take a store's play counts (launches reported by the store, by app name)
    /// into account, keeping the larger count per game and ignoring DLC.
    /// Writes only when at least one count grew; returns how many did.
    fn merge_store_play_count(
        &self,
        runner: Runner,
        games: &[Arc<GameInfo>],
        counts: &HashMap<String, u32>,
    ) -> usize {
        let data = self.snapshot();
        let updates = grown_play_counts(&data, runner, games, counts);
        if !updates.is_empty() {
            self.update(None, |d| apply_play_count_updates(d, &updates));
        }
        updates.len()
    }
}

/// Result of pulling playtime totals, last-played timestamps, and play counts
/// from a store into Irori's user data.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlaytimeSyncReport {
    /// Games whose total playtime grew from the store's records.
    pub playtime_games: usize,
    /// Games whose last-played timestamp moved forward from the store's records.
    pub last_played_games: usize,
    /// Games whose play count grew from the store's records.
    pub play_count_games: usize,
}

impl PlaytimeSyncReport {
    /// Whether any playtime field changed for any game.
    pub(crate) fn changed(self) -> bool {
        self.playtime_games > 0 || self.last_played_games > 0 || self.play_count_games > 0
    }

    /// Best summary count of updated games for user-facing feedback.
    pub fn updated_games(self) -> usize {
        self.playtime_games
            .max(self.last_played_games)
            .max(self.play_count_games)
    }
}

impl Backend {
    /// Take one store's own playtime totals, last-played times, and play counts
    /// into Irori's user data.
    pub(crate) async fn sync_single_store_playtime(&self, store: &DynStore) -> PlaytimeSyncReport {
        let mut report = PlaytimeSyncReport::default();
        let games = store.games();
        match store.remote_playtime().await {
            Ok(totals) if !totals.is_empty() => {
                let grown = self
                    .userdata
                    .merge_store_playtime(store.runner(), &games, &totals);
                if grown > 0 {
                    report.playtime_games = grown;
                    tracing::info!(
                        "{} playtime: {grown} games had more time recorded there",
                        store.runner().store_name()
                    );
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("{} playtime: {e:#}", store.runner().store_name()),
        }
        match store.remote_last_played().await {
            Ok(times) if !times.is_empty() => {
                let updated = self
                    .userdata
                    .merge_store_last_played(store.runner(), &games, &times);
                if updated > 0 {
                    report.last_played_games = updated;
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("{} last played: {e:#}", store.runner().store_name()),
        }
        let counts: HashMap<String, u32> = games
            .iter()
            .filter(|g| !g.is_dlc)
            .filter_map(|g| {
                store
                    .remote_play_count(&g.app_name)
                    .map(|count| (g.app_name.clone(), count))
            })
            .collect();
        if !counts.is_empty() {
            let updated = self
                .userdata
                .merge_store_play_count(store.runner(), &games, &counts);
            if updated > 0 {
                report.play_count_games = updated;
            }
        }
        report
    }

    /// Take every logged-in store's own playtime totals, last-played times,
    /// and play counts into Irori's user data. When `offline` is true, only
    /// stores whose local data can be read offline are synced.
    pub(crate) async fn sync_store_playtime(&self, offline: bool) -> bool {
        let mut changed = false;
        for store in self
            .stores()
            .into_iter()
            .filter(|s| s.is_logged_in())
            .filter(|s| !offline || s.descriptor().capabilities.refreshes_offline)
        {
            if self.sync_single_store_playtime(&store).await.changed() {
                changed = true;
            }
        }
        changed
    }

    /// Pull already-loaded playtime, last-played timestamps, and play counts
    /// from `runner` without triggering a full store refresh, rebuilding the
    /// library if any game changed.
    pub async fn sync_store_playtime_for(
        &self,
        runner: &Runner,
    ) -> anyhow::Result<PlaytimeSyncReport> {
        let store = self
            .store(runner)
            .ok_or_else(|| anyhow::anyhow!("{runner} is not available"))?;
        if !store.is_logged_in() {
            return Ok(PlaytimeSyncReport::default());
        }
        let report = self.sync_single_store_playtime(&store).await;
        if report.changed() {
            self.rebuild_library();
        }
        Ok(report)
    }

    /// Refresh `runner` and immediately pull its playtime, last-played
    /// timestamps, and play counts into Irori's user data.
    pub async fn sync_store_playtime_now(
        &self,
        runner: &Runner,
    ) -> anyhow::Result<PlaytimeSyncReport> {
        let store = self
            .store(runner)
            .ok_or_else(|| anyhow::anyhow!("{runner} is not available"))?;
        let refreshes_offline = store.descriptor().capabilities.refreshes_offline;
        if !refreshes_offline {
            self.ensure_online()?;
        }
        let result = store.refresh(true).await;
        self.note_login(runner, result.as_ref().err());
        result?;
        let report = if (!self.working_offline() || refreshes_offline) && store.is_logged_in() {
            self.sync_single_store_playtime(&store).await
        } else {
            PlaytimeSyncReport::default()
        };
        self.rebuild_library();
        Ok(report)
    }
}

#[cfg(test)]
mod tests;
