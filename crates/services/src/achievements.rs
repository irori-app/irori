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

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{Achievement, GameId, Notice, NoticeLevel, Paths};
use irori_core_io::json_store;
use irori_settings_schema::RA_GAME_ID_KEY;
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};

use crate::Backend;
use crate::file_achievements::Answer;
pub use session::AchievementInterest;

use irori_file_achievements::index::new_unlocks;
pub use irori_file_achievements::index::{
    AchievementIndex, AchievementTotals, GameAchievements, Unlock,
};

/// Names an unlock notice lists before "and N more".
const NOTICE_NAMES: usize = 3;
/// Unlocks of a running game waiting for the UI, at most this many per game.
const LIVE_PER_GAME: usize = 50;

/// The index and where it lives.
pub(crate) struct AchievementStore {
    path: PathBuf,
    index: RwLock<Option<Arc<AchievementIndex>>>,
    /// One read-modify-write at a time.
    write: tokio::sync::Mutex<()>,
    dirty: std::sync::atomic::AtomicBool,
    sessions: session::Sessions,
    /// Unlocks a running game made that the UI hasn't shown yet, by game key.
    live: Mutex<HashMap<String, Vec<Achievement>>>,
}

impl Default for AchievementStore {
    fn default() -> Self {
        Self::at(Paths::get().state_dir().join("achievements.json"))
    }
}

impl AchievementStore {
    fn at(path: PathBuf) -> Self {
        Self {
            path,
            dirty: Default::default(),
            sessions: Default::default(),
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
}

impl Backend {
    async fn fetch_achievements(&self, id: &GameId, language: &str) -> Result<Answer> {
        match self.file_achievements(id, language).await {
            Some(answer) => answer,
            None => {
                let store = self
                    .store(&id.runner)
                    .with_context(|| format!("{} is not available", id.runner.store_name()))?;
                store
                    .achievements(&id.app_name, language)
                    .await
                    .map(Into::into)
            }
        }
    }

    /// A game's achievements from its store, recorded for the totals.
    pub async fn achievements(&self, id: &GameId, language: &str) -> Result<Arc<Vec<Achievement>>> {
        if let Some(answer) = self.session_answer(id, language) {
            return Ok(answer.list);
        }
        let fetched = self.fetch_achievements(id, language).await;
        let store = &self.achievement_store;
        let _one = store.write.lock().await;
        // A session may have published while this request waited on a store.
        if let Some(active) = self.session_answer(id, language) {
            return Ok(active.list);
        }
        let answer = fetched?;
        let key = id.key();
        if store.tracks_local(&key, answer.identity.is_some()) {
            return Ok(answer.list);
        }
        let mut index = store.current().await;
        AchievementIndex::update(&mut index, key, answer.entry());
        store.persist(index).await;
        Ok(answer.list)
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
        (!game.partial && game.total > 0).then_some((game.unlocked, game.total))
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

mod record;
mod scan;
mod session;
mod watch;

#[cfg(test)]
use watch::{
    LIVE_EPIC_MAX, LIVE_EPIC_OK, LIVE_FILES, LIVE_STEAM_AURELIA_OK, LIVE_STEAM_AURELIA_RETRY,
    LIVE_STORE, LIVE_XBOX_OK, LIVE_XBOX_RETRY, Source, has_native_unlock_overlay,
    live_poll_interval, oldest_first,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod watch_tests;
