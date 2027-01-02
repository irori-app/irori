//! Change detection and persistence shared by interactive and batch updates.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use irori_core::AchievementSummary;
use irori_core_io::json_store;

use super::{AchievementIndex, AchievementStore, Answer, GameAchievements};

impl AchievementStore {
    /// An unchanged answer retains the shared Arc, including its timestamp.
    /// Keep failed writes pending until a later record or reconciliation.
    pub(super) async fn persist(&self, index: Arc<AchievementIndex>) {
        if !Arc::ptr_eq(&index, &self.cached()) {
            *self.index.write() = Some(index.clone());
            self.dirty.store(true, Ordering::Relaxed);
        }
        if !self.dirty.load(Ordering::Relaxed) {
            return;
        }
        let path = self.path.clone();
        match irori_core::task::spawn_blocking(move || json_store::write(&path, &*index)).await {
            Ok(Ok(())) => self.dirty.store(false, Ordering::Relaxed),
            Ok(Err(e)) => tracing::warn!("saving achievement totals: {e:#}"),
            Err(e) => tracing::warn!("achievement writer failed: {e}"),
        }
    }

    /// Restore the matching profile when a game temporarily used its store.
    /// The watcher decides whether an identity transition is silent.
    pub(crate) async fn record_answer(
        &self,
        key: String,
        answer: &Answer,
    ) -> Option<GameAchievements> {
        let _one = self.write.lock().await;
        let mut index = self.current().await;
        let before = index.previous(&key, answer.identity.as_deref()).cloned();
        AchievementIndex::update(&mut index, key, answer.entry());
        self.persist(index).await;
        before
    }

    pub(super) async fn record_batch_with_summaries(
        &self,
        batch: HashMap<String, Answer>,
        summaries: HashMap<String, AchievementSummary>,
    ) {
        if batch.is_empty() && summaries.is_empty() {
            return;
        }
        let _one = self.write.lock().await;
        let mut index = self.current().await;
        for (key, s) in summaries {
            if self.tracks_local(&key, false) {
                continue;
            }
            let now = GameAchievements {
                total: s.total,
                unlocked: s.unlocked,
                hardcore: s.hardcore,
                beaten: s.beaten,
                mastered: s.mastered,
                ..index.previous(&key, None).cloned().unwrap_or_default()
            };
            AchievementIndex::update(&mut index, key, now);
        }
        for (key, answer) in batch {
            if self.tracks_local(&key, answer.identity.is_some()) {
                continue;
            }
            AchievementIndex::update(&mut index, key, answer.entry());
        }
        self.persist(index).await;
    }

    #[cfg(test)]
    pub(super) fn apply_entry(
        index: &mut AchievementIndex,
        key: String,
        list: &[irori_core::Achievement],
    ) {
        let mut arc = Arc::new(std::mem::take(index));
        AchievementIndex::update(&mut arc, key, GameAchievements::from_list(list));
        *index = Arc::unwrap_or_clone(arc);
    }
}

impl AchievementStore {
    /// Queue live extension-reported unlocks (capped at `LIVE_PER_GAME` per game).
    pub(crate) fn push_live_unlocks(&self, key: &str, unlocks: Vec<irori_core::Achievement>) {
        let mut live = self.live.lock();
        let entry = live.entry(key.to_owned()).or_default();
        for ach in unlocks {
            if entry.len() < super::LIVE_PER_GAME && !entry.iter().any(|e| e.id == ach.id) {
                entry.push(ach);
            }
        }
    }

    /// Merge extension-provided history without modifying a store's completion,
    /// points, notifications, live session or account identity.
    pub(crate) async fn import_history(
        &self,
        key: String,
        rows: Vec<super::Unlock>,
    ) -> anyhow::Result<usize> {
        let _one = self.write.lock().await;
        let cached = self.index.read().clone();
        let path = self.path.clone();
        let (index, added) = irori_core::task::spawn_blocking(move || -> anyhow::Result<_> {
            irori_services_userdata::extension_library::merge_history(&path, cached, key, rows)
        })
        .await??;
        if added > 0 {
            *self.index.write() = Some(index);
            self.dirty.store(false, Ordering::Relaxed);
        }
        Ok(added)
    }
}
