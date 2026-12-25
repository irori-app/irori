//! Library-wide achievement scanning with batch summary support.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::util::unix_now;
use irori_core::{
    Achievement, AchievementGameCandidate, AchievementSummary, GameId, Runner, json_store,
};

use super::{AchievementIndex, AchievementStore, GameAchievements};
use crate::Backend;

impl AchievementStore {
    fn apply_summary(index: &mut AchievementIndex, key: String, summary: AchievementSummary) {
        let before = index.games.get(&key).cloned();
        let mut now = match before.as_ref() {
            Some(prev) => GameAchievements {
                total: summary.total,
                unlocked: summary.unlocked,
                hardcore: summary.hardcore,
                beaten: summary.beaten,
                mastered: summary.mastered,
                updated: unix_now(),
                ..prev.clone()
            },
            None => GameAchievements {
                total: summary.total,
                unlocked: summary.unlocked,
                hardcore: summary.hardcore,
                beaten: summary.beaten,
                mastered: summary.mastered,
                updated: unix_now(),
                ..Default::default()
            },
        };
        if let Some(before) = &before {
            now.keep_history(before);
        }
        if now.history.is_empty() && summary.total == 0 {
            index.games.remove(&key);
        } else {
            index.games.insert(key, now);
        }
    }

    /// Record a batch of scanned games and batch summaries in a single index
    /// clone and disk write instead of O(N²) clone-and-rewrite cycles.
    pub(super) async fn record_batch_with_summaries(
        &self,
        batch: HashMap<String, Vec<Achievement>>,
        summaries: HashMap<String, AchievementSummary>,
    ) {
        if batch.is_empty() && summaries.is_empty() {
            return;
        }
        let _one = self.write.lock().await;
        let mut index = (*self.current().await).clone();
        for (key, summary) in summaries {
            Self::apply_summary(&mut index, key, summary);
        }
        for (key, list) in batch {
            Self::apply_entry(&mut index, key, &list);
        }
        let index = Arc::new(index);
        *self.index.write() = Some(index.clone());
        let path = self.path.clone();
        let result =
            irori_core::task::spawn_blocking(move || json_store::write(&path, &*index)).await;
        if let Ok(Err(e)) = result {
            tracing::warn!("saving achievement totals: {e:#}");
        }
    }
}

impl Backend {
    /// Ask the stores for the achievements of `ids` so totals cover games not
    /// opened yet. Stores that implement [`irori_core::Store::achievement_summaries`]
    /// (such as RetroAchievements batch completion progress) are queried once
    /// per store before falling back to per-game `Self::fetch_achievements`
    /// for remaining games. Returns how many games have achievements.
    pub async fn scan_achievements(&self, ids: Vec<GameId>) -> usize {
        let language = self.settings.app().ui_language.clone();
        let mut found = 0usize;
        let mut summaries: HashMap<String, AchievementSummary> = HashMap::new();
        let mut handled: HashSet<GameId> = HashSet::new();

        // Group ids by runner (preserving first-seen runner order) for stores
        // that support batch completion summaries.
        let mut runners: Vec<Runner> = Vec::new();
        let mut apps_by_runner: HashMap<Runner, Vec<String>> = HashMap::new();
        for id in &ids {
            if !apps_by_runner.contains_key(&id.runner) {
                runners.push(id.runner.clone());
            }
            apps_by_runner
                .entry(id.runner.clone())
                .or_default()
                .push(id.app_name.to_string());
        }

        for runner in runners {
            if !self.is_online() {
                break;
            }
            let Some(store) = self.store(&runner) else {
                continue;
            };
            let Some(app_names) = apps_by_runner.get(&runner) else {
                continue;
            };
            match store.achievement_summaries(app_names).await {
                Ok(batch) if !batch.is_empty() => {
                    for (app_name, summary) in batch {
                        if summary.total > 0 {
                            found += 1;
                        }
                        let gid = GameId::new(runner.clone(), app_name);
                        summaries.insert(gid.key(), summary);
                        handled.insert(gid);
                    }
                }
                Ok(_) => {}
                Err(e) => tracing::debug!("batch achievements of {runner:?}: {e:#}"),
            }
        }

        let mut batch: HashMap<String, Vec<Achievement>> = HashMap::new();
        for id in ids {
            if handled.contains(&id) {
                continue;
            }
            if !self.is_online() && !self.has_local_achievements(&id).await {
                continue;
            }
            match self.fetch_achievements(&id, &language).await {
                Ok(list) => {
                    if !list.is_empty() {
                        found += 1;
                    }
                    batch.insert(id.key(), list);
                }
                Err(e) => tracing::debug!("achievements of {id}: {e:#}"),
            }
        }

        self.achievement_store
            .record_batch_with_summaries(batch, summaries)
            .await;
        found
    }

    /// Search cached RetroAchievements games for `system` matching `query`
    /// (used by the manual RA link dialog for 1-click selection).
    pub async fn search_ra_games(
        &self,
        system: &str,
        query: &str,
    ) -> Vec<AchievementGameCandidate> {
        let Some(store) = self.store(&Runner::Emulation) else {
            return Vec::new();
        };
        store.search_achievement_games(system, query).await
    }
}
