//! Library-wide achievement scanning with batch summary support.

use crate::Backend;
use irori_core::{AchievementGameCandidate, AchievementSummary, GameId, Runner};
use std::collections::{HashMap, HashSet};

impl Backend {
    /// Ask the stores for the achievements of `ids` so totals cover games not
    /// opened yet. Stores that implement [`irori_core::Store<irori_settings_schema::GameSettings>::achievement_summaries`]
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
                        let gid = GameId::new(runner.clone(), app_name);
                        if self.file_game(&gid).is_some() {
                            continue;
                        }
                        if summary.total > 0 {
                            found += 1;
                        }
                        summaries.insert(gid.key(), summary);
                        handled.insert(gid);
                    }
                }
                Ok(_) => {}
                Err(e) => tracing::debug!("batch achievements of {runner:?}: {e:#}"),
            }
        }

        let mut batch = HashMap::new();
        for id in ids {
            if handled.contains(&id) {
                continue;
            }
            if !self.is_online() && !self.has_local_achievements(&id).await {
                continue;
            }
            if let Some(answer) = self.session_answer(&id, &language) {
                found += usize::from(!answer.list.is_empty());
                continue;
            }
            match self.fetch_achievements(&id, &language).await {
                Ok(answer) => {
                    if !answer.list.is_empty() {
                        found += 1;
                    }
                    batch.insert(id.key(), answer);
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
