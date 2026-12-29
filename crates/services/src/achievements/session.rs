//! Active answers and notification-free UI demand live only for the session.

use std::collections::HashMap;
use std::sync::Arc;

use irori_core::GameId;
use parking_lot::Mutex;
use tokio::sync::watch;

use super::{AchievementStore, Answer, Backend};

#[derive(Default)]
pub(super) struct Sessions {
    active: Mutex<HashMap<String, Active>>,
    viewers: Arc<Viewers>,
}

#[derive(Default)]
struct Active {
    answer: Option<(String, Answer)>,
    uncovered: bool,
}

#[derive(Default)]
struct Viewing {
    count: usize,
    final_answer: Option<(String, Answer)>,
}

struct Viewers {
    counts: Mutex<HashMap<String, Viewing>>,
    changed: watch::Sender<()>,
}

impl Default for Viewers {
    fn default() -> Self {
        Self {
            counts: Mutex::default(),
            changed: watch::channel(()).0,
        }
    }
}

/// Hold while a screen is consuming live progress. Dropping the final
/// handle cancels recovery ticks if the user also disabled notifications.
#[must_use]
pub struct AchievementInterest {
    key: String,
    viewers: Arc<Viewers>,
}

impl Drop for AchievementInterest {
    fn drop(&mut self) {
        let mut counts = self.viewers.counts.lock();
        if let Some(count) = counts.get_mut(&self.key) {
            count.count -= 1;
            if count.count == 0 {
                counts.remove(&self.key);
                self.viewers.changed.send_replace(());
            }
        }
    }
}

impl Backend {
    pub fn watch_achievement_progress(&self, id: &GameId) -> AchievementInterest {
        let viewers = self.achievement_store.sessions.viewers.clone();
        let key = id.key();
        {
            let mut counts = viewers.counts.lock();
            let count = counts.entry(key.clone()).or_default();
            count.count += 1;
            if count.count == 1 {
                viewers.changed.send_replace(());
            }
        }
        AchievementInterest { key, viewers }
    }

    /// Reuse the post-sync answer only on an event-driven refresh. Manual
    /// requests still read the game and the final viewer releases the list.
    pub fn published_achievements(
        &self,
        id: &GameId,
        language: &str,
    ) -> Option<Arc<Vec<irori_core::Achievement>>> {
        if let Some(answer) = self.session_answer(id, language) {
            return Some(answer.list);
        }
        let viewers = self.achievement_store.sessions.viewers.counts.lock();
        let (lang, answer) = viewers.get(&id.key())?.final_answer.as_ref()?;
        (lang == language && (answer.identity.is_none() || self.settings.app().file_achievements))
            .then(|| answer.list.clone())
    }

    pub(super) fn session_answer(&self, id: &GameId, language: &str) -> Option<Answer> {
        let app = self.settings.app();
        if !app.file_achievements {
            return None;
        }
        let sessions = self.achievement_store.sessions.active.lock();
        let active = sessions.get(&id.key())?;
        let (lang, answer) = active.answer.as_ref()?;
        (lang == language
            && (!active.uncovered
                || app.achievement_notices
                || self.achievement_store.has_interest(id)))
        .then(|| answer.clone())
    }
}

impl AchievementStore {
    /// An explicit page load can see the first file during the debounce window.
    /// Let the watcher own the comparison, even before it publishes a snapshot.
    pub(super) fn tracks_local(&self, key: &str, local: bool) -> bool {
        self.sessions
            .active
            .lock()
            .get(key)
            .is_some_and(|active| local || active.answer.is_some())
    }

    pub(super) fn has_interest(&self, id: &GameId) -> bool {
        self.sessions.viewers.counts.lock().contains_key(&id.key())
    }

    pub(super) fn interest_changes(&self) -> watch::Receiver<()> {
        self.sessions.viewers.changed.subscribe()
    }

    pub(super) fn set_uncovered(&self, id: &GameId, uncovered: bool) {
        self.sessions
            .active
            .lock()
            .entry(id.key())
            .or_default()
            .uncovered = uncovered;
    }

    pub(super) fn publish_final(&self, id: &GameId, language: &str, answer: &Answer) -> bool {
        let mut viewers = self.sessions.viewers.counts.lock();
        let Some(viewer) = viewers.get_mut(&id.key()) else {
            return false;
        };
        viewer.final_answer = Some((language.to_owned(), answer.clone()));
        true
    }

    pub(super) fn publish_session(&self, id: &GameId, language: &str, answer: &Answer) -> bool {
        if let Some(viewer) = self.sessions.viewers.counts.lock().get_mut(&id.key()) {
            viewer.final_answer = None;
        }
        let mut sessions = self.sessions.active.lock();
        let active = sessions.entry(id.key()).or_default();
        if answer.identity.is_none() {
            return active.answer.take().is_some();
        }
        if let Some((lang, old)) = &active.answer
            && lang == language
            && old == answer
        {
            return false;
        }
        active.answer = Some((language.to_owned(), answer.clone()));
        true
    }

    pub(super) fn clear_session(&self, id: &GameId) {
        let key = id.key();
        self.sessions.active.lock().remove(&key);
        self.live.lock().remove(&key);
    }
}
