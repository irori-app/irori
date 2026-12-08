//! Store-side playtime, last-played, and play-count synchronization.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::game::PlaytimeRecord;
use irori_core::{DynStore, GameId, GameInfo, Runner};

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
pub(crate) fn merge_backup_playtime_record(
    c: &mut PlaytimeRecord,
    b: &PlaytimeRecord,
    seconds: u64,
) {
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
        let key = GameId::new(runner, app.as_str()).key();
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
    pub fn merge_store_play_count(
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

impl Backend {
    /// Take one store's own playtime totals, last-played times, and play counts
    /// into Irori's user data. Returns whether anything changed.
    pub(crate) async fn sync_single_store_playtime(&self, store: &DynStore) -> bool {
        let mut changed = false;
        let games = store.games();
        match store.remote_playtime().await {
            Ok(totals) if !totals.is_empty() => {
                let grown = self
                    .userdata
                    .merge_store_playtime(store.runner(), &games, &totals);
                if grown > 0 {
                    changed = true;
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
                if self
                    .userdata
                    .merge_store_last_played(store.runner(), &games, &times)
                    > 0
                {
                    changed = true;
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
        if !counts.is_empty()
            && self
                .userdata
                .merge_store_play_count(store.runner(), &games, &counts)
                > 0
        {
            changed = true;
        }
        changed
    }

    /// Take every logged-in store's own playtime totals, last-played times,
    /// and play counts into Irori's user data. Returns whether anything changed.
    pub(crate) async fn sync_store_playtime(&self) -> bool {
        let mut changed = false;
        for store in self.stores.values().filter(|s| s.is_logged_in()) {
            if self.sync_single_store_playtime(store).await {
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_store_play_count_keeps_higher_values_and_skips_dlc() {
        let mut data = UserData::default();
        let game = Arc::new(GameInfo {
            runner: Some(Runner::Psn),
            app_name: "PPSA01341_00".into(),
            title: "Astro's Playroom".into(),
            ..Default::default()
        });
        let dlc = Arc::new(GameInfo {
            runner: Some(Runner::Psn),
            app_name: "PPSA01341_DLC".into(),
            title: "DLC".into(),
            is_dlc: true,
            ..Default::default()
        });
        let games = vec![game, dlc];

        let counts = HashMap::from([
            ("PPSA01341_00".to_string(), 14),
            ("PPSA01341_DLC".to_string(), 99),
        ]);
        let updates = grown_play_counts(&data, Runner::Psn, &games, &counts);
        assert_eq!(updates.len(), 1);
        apply_play_count_updates(&mut data, &updates);
        assert_eq!(data.playtime["psn:PPSA01341_00"].play_count, Some(14));
        assert!(!data.playtime.contains_key("psn:PPSA01341_DLC"));

        // Lower count does not overwrite higher count.
        let lower = HashMap::from([("PPSA01341_00".to_string(), 5)]);
        assert!(grown_play_counts(&data, Runner::Psn, &games, &lower).is_empty());

        // Higher count updates cleanly.
        let higher = HashMap::from([("PPSA01341_00".to_string(), 22)]);
        let updates = grown_play_counts(&data, Runner::Psn, &games, &higher);
        assert_eq!(updates.len(), 1);
        apply_play_count_updates(&mut data, &updates);
        assert_eq!(data.playtime["psn:PPSA01341_00"].play_count, Some(22));
    }
}
