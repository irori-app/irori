//! Achievements across the library. Every answer a store gives
//! ([`Backend::achievements`]) is summed up per game in
//! `state/achievements.json`, which the stats page totals without asking
//! any store. Each game's unlock history there only grows: an unlock a
//! later answer leaves out (another account, a store that forgot it) stays,
//! with the earliest time known. After a session the game's achievements
//! are asked for again and, when `iroriAchievementNotices` is on, new
//! unlocks are announced.
//!
//! While a game runs, with notices on, unlocks are announced as they
//! happen ([`irori_core::Event::AchievementsUnlocked`], shown over the game by the UI).
//! Services follow the store's own signal where it has one
//! ([`irori_core::AchievementSignal`]: GOG's Galaxy service reports unlocks, Steam
//! writes the game's stats file) and ask nothing in between; otherwise
//! they ask every few minutes, and only during the session.
//!
//! With `iroriFileAchievements` on, games whose files hold an emulator's
//! achievements answer from those files instead of their store
//! ([`crate::file_achievements`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::util::{parse_rfc3339, unix_now};
use irori_core::{
    Achievement, AchievementKind, GameId, Notice, NoticeLevel, Paths, RA_GAME_ID_KEY, json_store,
};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

use crate::Backend;

/// Unlocks kept per game for "recently unlocked" lists.
const RECENT_PER_GAME: usize = 5;
/// Names an unlock notice lists before "and N more".
const NOTICE_NAMES: usize = 3;

/// One unlocked achievement, as the totals keep it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unlock {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// RFC 3339; empty when the store gave no date.
    pub at: String,
    pub rarity: f32,
    pub points: u32,
    pub hardcore: bool,
}

/// What one game's achievements add up to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameAchievements {
    pub total: usize,
    pub unlocked: usize,
    pub hardcore: usize,
    pub points_total: u64,
    pub points_unlocked: u64,
    /// True when the game's progression and win-condition achievements are satisfied.
    #[serde(default)]
    pub beaten: bool,
    /// True when every achievement in the set is unlocked in hardcore mode.
    #[serde(default)]
    pub mastered: bool,
    /// Unix time of the answer.
    pub updated: u64,
    /// Every unlocked id, to tell new unlocks from old ones.
    pub unlocked_ids: BTreeSet<String>,
    /// The latest unlocks, newest first.
    pub recent: Vec<Unlock>,
    /// The rarest unlock.
    pub rarest: Option<Unlock>,
    /// Every unlock ever answered, newest first (undated ones last). Only
    /// grows: see `GameAchievements::keep_history`.
    pub history: Vec<Unlock>,
}

impl GameAchievements {
    pub(crate) fn from_list(list: &[Achievement]) -> Self {
        let unlock = |a: &Achievement| Unlock {
            id: a.id.clone(),
            name: a.name.clone(),
            icon: a.image_unlocked.clone(),
            at: a.unlock_time().unwrap_or_default().to_string(),
            rarity: a.rarity,
            points: a.points,
            hardcore: a.hardcore_unlocked_at.is_some(),
        };
        let mut unlocked: Vec<&Achievement> = list.iter().filter(|a| a.is_unlocked()).collect();
        irori_core::util::sort_by_key(&mut unlocked, |a| {
            std::cmp::Reverse(a.unlock_time().and_then(parse_rfc3339))
        });
        let rarest = unlocked
            .iter()
            .filter(|a| a.rarity > 0.0)
            .min_by(|a, b| a.rarity.total_cmp(&b.rarity))
            .map(|a| unlock(a));
        let history: Vec<Unlock> = unlocked.iter().map(|a| unlock(a)).collect();
        let hardcore = list
            .iter()
            .filter(|a| a.hardcore_unlocked_at.is_some())
            .count();
        let has_progression = list
            .iter()
            .any(|a| a.kind == Some(AchievementKind::Progression));
        let has_win = list
            .iter()
            .any(|a| a.kind == Some(AchievementKind::WinCondition));
        let beaten = if has_progression || has_win {
            let all_progression = list
                .iter()
                .filter(|a| a.kind == Some(AchievementKind::Progression))
                .all(Achievement::is_unlocked);
            let any_win = !has_win
                || list
                    .iter()
                    .any(|a| a.kind == Some(AchievementKind::WinCondition) && a.is_unlocked());
            all_progression && any_win
        } else {
            false
        };
        let mastered = !list.is_empty() && hardcore == list.len();
        Self {
            total: list.len(),
            unlocked: unlocked.len(),
            hardcore,
            points_total: list.iter().map(|a| a.points as u64).sum(),
            points_unlocked: unlocked.iter().map(|a| a.points as u64).sum(),
            beaten,
            mastered,
            updated: unix_now(),
            unlocked_ids: unlocked.iter().map(|a| a.id.clone()).collect(),
            recent: history.iter().take(RECENT_PER_GAME).cloned().collect(),
            rarest,
            history,
        }
    }

    pub(crate) fn is_perfect(&self) -> bool {
        self.total > 0 && self.unlocked == self.total
    }

    pub(crate) fn is_mastered(&self) -> bool {
        self.mastered || (self.total > 0 && self.hardcore == self.total)
    }

    /// Keep what `before` knew that this answer doesn't: unlocks it leaves
    /// out stay in the history (and count as seen), and an unlock keeps the
    /// earliest time either gave it. Names and icons follow this answer.
    pub(crate) fn keep_history(&mut self, before: &GameAchievements) {
        // Totals written before the history was kept have only the latest.
        let earlier = if before.history.is_empty() {
            &before.recent
        } else {
            &before.history
        };
        let by_id: HashMap<String, usize> = self
            .history
            .iter()
            .enumerate()
            .map(|(ix, u)| (u.id.clone(), ix))
            .collect();
        for old in earlier {
            match by_id.get(&old.id) {
                Some(&ix) => {
                    let now = &mut self.history[ix];
                    let earlier_time = match (parse_rfc3339(&old.at), parse_rfc3339(&now.at)) {
                        (Some(a), Some(b)) => a < b,
                        (Some(_), None) => true,
                        _ => false,
                    };
                    if earlier_time {
                        now.at = old.at.clone();
                    }
                }
                None => self.history.push(old.clone()),
            }
        }
        self.history
            .sort_by_key(|u| std::cmp::Reverse(parse_rfc3339(&u.at).unwrap_or(i64::MIN)));
        self.unlocked_ids
            .extend(before.unlocked_ids.iter().cloned());
        self.unlocked_ids
            .extend(self.history.iter().map(|u| u.id.clone()));
        self.recent = self.history.iter().take(RECENT_PER_GAME).cloned().collect();
    }

    /// The unlocks to count by time: the history, or the latest few in
    /// totals written before it was kept.
    fn dated_unlocks(&self) -> &[Unlock] {
        if self.history.is_empty() {
            &self.recent
        } else {
            &self.history
        }
    }
}

/// Every game's achievements known so far, keyed by [`GameId::key`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AchievementIndex {
    pub games: BTreeMap<String, GameAchievements>,
}

/// Achievements of the whole library.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AchievementTotals {
    /// Games with achievements.
    pub games: usize,
    pub total: usize,
    pub unlocked: usize,
    pub hardcore: usize,
    pub perfect: usize,
    pub points: u64,
    /// The latest unlocks across games, newest first, with their game key.
    pub recent: Vec<(String, Unlock)>,
    /// The rarest unlock across games, with its game key.
    pub rarest: Option<(String, Unlock)>,
}

impl AchievementIndex {
    /// Sum up the games `counts` accepts (games still in the library).
    pub fn totals(&self, counts: impl Fn(&str) -> bool, recent: usize) -> AchievementTotals {
        let mut t = AchievementTotals::default();
        let mut all_recent: Vec<(String, Unlock)> = Vec::new();
        for (key, g) in self.games.iter().filter(|(k, g)| g.total > 0 && counts(k)) {
            t.games += 1;
            t.total += g.total;
            t.unlocked += g.unlocked;
            t.hardcore += g.hardcore;
            t.points += g.points_unlocked;
            t.perfect += g.is_perfect() as usize;
            all_recent.extend(g.recent.iter().map(|u| (key.clone(), u.clone())));
            if let Some(r) = &g.rarest
                && t.rarest.as_ref().is_none_or(|(_, b)| r.rarity < b.rarity)
            {
                t.rarest = Some((key.clone(), r.clone()));
            }
        }
        irori_core::util::sort_by_key(&mut all_recent, |(_, u)| {
            std::cmp::Reverse(parse_rfc3339(&u.at))
        });
        all_recent.truncate(recent);
        t.recent = all_recent;
        t
    }

    /// Unlocks in `[from, until)` (Unix times) across `counts`' games.
    pub fn unlocked_between(&self, counts: impl Fn(&str) -> bool, from: i64, until: i64) -> usize {
        self.games
            .iter()
            .filter(|(k, _)| counts(k))
            .flat_map(|(_, g)| g.dated_unlocks())
            .filter_map(|u| parse_rfc3339(&u.at))
            .filter(|t| (from..until).contains(t))
            .count()
    }
}

/// Unlocks of a running game waiting for the UI, at most this many per game.
const LIVE_PER_GAME: usize = 50;

/// The index and where it lives.
pub(crate) struct AchievementStore {
    path: PathBuf,
    index: RwLock<Option<Arc<AchievementIndex>>>,
    /// One read-modify-write at a time.
    write: tokio::sync::Mutex<()>,
    /// Unlocks a running game made that the UI hasn't shown yet, by game key.
    live: Mutex<HashMap<String, Vec<Achievement>>>,
}

impl Default for AchievementStore {
    fn default() -> Self {
        Self {
            path: Paths::get().state_dir().join("achievements.json"),
            index: RwLock::new(None),
            write: tokio::sync::Mutex::new(()),
            live: Mutex::new(HashMap::new()),
        }
    }
}

static EMPTY_ACHIEVEMENT_INDEX: Lazy<Arc<AchievementIndex>> =
    Lazy::new(|| Arc::new(AchievementIndex::default()));

impl AchievementStore {
    pub(crate) fn cached(&self) -> Arc<AchievementIndex> {
        self.index
            .read()
            .clone()
            .unwrap_or_else(|| Arc::clone(&EMPTY_ACHIEVEMENT_INDEX))
    }

    pub(super) async fn current(&self) -> Arc<AchievementIndex> {
        if let Some(i) = self.index.read().clone() {
            return i;
        }
        let path = self.path.clone();
        let loaded: AchievementIndex =
            irori_core::task::spawn_blocking(move || json_store::read_or_default(&path))
                .await
                .unwrap_or_default();
        let loaded = Arc::new(loaded);
        let mut slot = self.index.write();
        slot.get_or_insert(loaded).clone()
    }

    pub(super) fn apply_entry(
        index: &mut AchievementIndex,
        key: String,
        list: &[Achievement],
    ) -> Option<GameAchievements> {
        let before = index.games.get(&key).cloned();
        if list.is_empty()
            && let Some(prev) = &before
            && (prev.unlocked > 0 || !prev.history.is_empty())
        {
            return before;
        }
        let mut now = GameAchievements::from_list(list);
        if let Some(before) = &before {
            now.keep_history(before);
        }
        if now.history.is_empty() && list.is_empty() {
            index.games.remove(&key);
        } else {
            index.games.insert(key, now);
        }
        before
    }

    /// Record a game's answer; returns what it was before.
    pub(super) async fn record(
        &self,
        key: String,
        list: &[Achievement],
    ) -> Option<GameAchievements> {
        let _one = self.write.lock().await;
        let mut index = (*self.current().await).clone();
        let before = Self::apply_entry(&mut index, key, list);
        let index = Arc::new(index);
        *self.index.write() = Some(index.clone());
        let path = self.path.clone();
        let result =
            irori_core::task::spawn_blocking(move || json_store::write(&path, &*index)).await;
        if let Ok(Err(e)) = result {
            tracing::warn!("saving achievement totals: {e:#}");
        }
        before
    }
}

/// Achievements of `list` unlocked that `before` didn't have.
pub(crate) fn new_unlocks<'a>(
    before: &GameAchievements,
    list: &'a [Achievement],
) -> Vec<&'a Achievement> {
    list.iter()
        .filter(|a| a.is_unlocked() && !before.unlocked_ids.contains(&a.id))
        .collect()
}

impl Backend {
    pub(super) async fn fetch_achievements(
        &self,
        id: &GameId,
        language: &str,
    ) -> Result<Vec<Achievement>> {
        match self.file_achievements(id, language).await {
            Some(answer) => answer,
            None => {
                let store = self
                    .store(&id.runner)
                    .with_context(|| format!("{} is not available", id.runner.store_name()))?;
                store.achievements(&id.app_name, language).await
            }
        }
    }

    /// A game's achievements from its store, recorded for the totals.
    pub async fn achievements(&self, id: &GameId, language: &str) -> Result<Arc<Vec<Achievement>>> {
        let list = self.fetch_achievements(id, language).await?;
        self.achievement_store.record(id.key(), &list).await;
        Ok(Arc::new(list))
    }

    /// What every game's achievements add up to, as last answered.
    pub async fn achievement_index(&self) -> Arc<AchievementIndex> {
        self.achievement_store.current().await
    }

    /// Last loaded achievement index snapshot without performing I/O.
    pub fn cached_achievement_index(&self) -> Arc<AchievementIndex> {
        self.achievement_store.cached()
    }

    /// Set or clear a game's manual RetroAchievements game ID override (`iroriRaGameId`),
    /// invalidating any cached achievement response for that game.
    pub async fn set_ra_game_id(&self, id: &GameId, ra_game_id: Option<u64>) -> Result<()> {
        let normalized = ra_game_id.filter(|v| *v > 0);
        let value = normalized.map(serde_json::Value::from);
        let settings = self.settings.clone();
        let save_id = id.clone();
        self.spawn_blocking(move || settings.set_game_value(&save_id, RA_GAME_ID_KEY, value))
            .await
            .context("saving manual RetroAchievements game id")?;
        if let Some(store) = self.store(&id.runner) {
            store.forget_achievements(&id.app_name).await;
        }
        Ok(())
    }

    /// How many of a game's achievements are unlocked, of how many, as last
    /// answered; `None` before an answer was read this run.
    pub fn achievement_progress(&self, id: &GameId) -> Option<(usize, usize)> {
        let index = self.achievement_store.index.read().clone()?;
        let game = index.games.get(&id.key())?;
        (game.total > 0).then_some((game.unlocked, game.total))
    }

    /// Every unlock of a game Irori has seen, newest first.
    pub async fn achievement_history(&self, id: &GameId) -> Vec<Unlock> {
        self.achievement_store
            .current()
            .await
            .games
            .get(&id.key())
            .map(|g| g.history.clone())
            .unwrap_or_default()
    }

    /// The unlocks a running game made since the UI last took them, oldest
    /// first (see [`irori_core::Event::AchievementsUnlocked`]).
    pub fn take_live_unlocks(&self, id: &GameId) -> Vec<Achievement> {
        self.achievement_store
            .live
            .lock()
            .remove(&id.key())
            .unwrap_or_default()
    }
}

/// The notice announcing `fresh` unlocks, if there are any.
pub fn unlock_notice(id: &GameId, title: &str, fresh: &[&Achievement]) -> Option<Notice> {
    let first = fresh.first()?;
    let names: Vec<&str> = fresh
        .iter()
        .take(NOTICE_NAMES)
        .map(|a| a.name.as_str())
        .collect();
    let names = names.join(", ");
    let more = fresh.len().saturating_sub(NOTICE_NAMES);
    let (title_key, message_key) = match (fresh.len(), more) {
        (1, _) => (
            "shell.notice.achievement_unlocked",
            "shell.notice.achievement_unlocked_message",
        ),
        (_, 0) => (
            "shell.notice.achievements_unlocked",
            "shell.notice.achievements_unlocked_message",
        ),
        _ => (
            "shell.notice.achievements_unlocked",
            "shell.notice.achievements_unlocked_more_message",
        ),
    };
    let english = if fresh.len() == 1 {
        format!("Achievement unlocked in {title}")
    } else {
        format!("{} achievements unlocked in {title}", fresh.len())
    };
    Some(
        Notice::new(NoticeLevel::Success, english)
            .message(if fresh.len() == 1 {
                first.name.clone()
            } else {
                names.clone()
            })
            .keys(
                title_key,
                Some(message_key),
                &[
                    ("title", title),
                    ("count", &fresh.len().to_string()),
                    ("name", &first.name),
                    ("names", &names),
                    ("more", &more.to_string()),
                ],
            )
            .game(id.clone()),
    )
}

mod scan;
mod watch;

#[cfg(test)]
use watch::{
    LIVE_FILES, LIVE_STORE, LIVE_XBOX_OK, LIVE_XBOX_RETRY, Source, live_poll_interval, oldest_first,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod watch_tests;
