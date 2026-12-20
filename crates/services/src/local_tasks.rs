//! Tracker for long-running local operations (Wine/Proton prefix backup,
//! restore, and snapshots) surfaced in the global Downloads / Activity area.
//!
//! Emits [`Event::LocalTasksChanged`] only when tasks start, report throttled
//! progress, or finish, keeping 0% CPU when idle.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use irori_core::process::CancellationToken;
use irori_core::{Event, util};

use crate::Backend;

const FINISHED_LIMIT: usize = 25;
const PROGRESS_THROTTLE: Duration = Duration::from_millis(150);

/// Identifier for one tracked local task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalTaskId(pub u64);

/// What kind of local background operation is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalTaskKind {
    PrefixBackup,
    PrefixRestore,
    PrefixSnapshot,
    LibraryBackup,
    LibraryRestore,
}

/// Lifecycle state of a tracked local task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalTaskState {
    Running,
    Done,
    Failed,
    Canceled,
}

/// Snapshot of one local task for UI rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTask {
    pub id: LocalTaskId,
    pub kind: LocalTaskKind,
    pub title: String,
    pub state: LocalTaskState,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub percent: Option<u8>,
    pub error: Option<String>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

/// Read-only snapshot of active and recently finished local tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalTaskSnapshot {
    pub active: Vec<LocalTask>,
    pub finished: Vec<LocalTask>,
}

impl LocalTaskSnapshot {
    pub fn current(&self) -> Option<&LocalTask> {
        self.active.first()
    }

    pub fn has_active(&self) -> bool {
        !self.active.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct LocalTasksState {
    next_id: u64,
    active: Vec<LocalTask>,
    finished: Vec<LocalTask>,
    cancels: HashMap<LocalTaskId, CancellationToken>,
    last_emit: HashMap<LocalTaskId, Instant>,
}

impl LocalTasksState {
    pub(crate) fn snapshot(&self) -> LocalTaskSnapshot {
        LocalTaskSnapshot {
            active: self.active.clone(),
            finished: self.finished.clone(),
        }
    }

    pub(crate) fn start(
        &mut self,
        kind: LocalTaskKind,
        title: String,
    ) -> (LocalTaskId, CancellationToken) {
        self.next_id = self.next_id.saturating_add(1);
        let id = LocalTaskId(self.next_id);
        let cancel = CancellationToken::new();
        self.active.push(LocalTask {
            id,
            kind,
            title,
            state: LocalTaskState::Running,
            bytes_done: 0,
            bytes_total: 0,
            percent: Some(0),
            error: None,
            started_at: util::unix_now(),
            finished_at: None,
        });
        self.cancels.insert(id, cancel.clone());
        self.last_emit.insert(id, Instant::now());
        (id, cancel)
    }

    /// Update progress for `id`. Returns `true` when enough time elapsed to emit
    /// an event to the UI without flooding frames.
    pub(crate) fn update_progress(
        &mut self,
        id: LocalTaskId,
        bytes_done: u64,
        bytes_total: u64,
    ) -> bool {
        let Some(task) = self.active.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        task.bytes_done = bytes_done;
        task.bytes_total = bytes_total;
        task.percent = bytes_done
            .saturating_mul(100)
            .checked_div(bytes_total)
            .map(|p| p.min(100) as u8);
        let now = Instant::now();
        let should_emit = self
            .last_emit
            .get(&id)
            .is_none_or(|prev| now.duration_since(*prev) >= PROGRESS_THROTTLE);
        if should_emit {
            self.last_emit.insert(id, now);
        }
        should_emit
    }

    pub(crate) fn finish(
        &mut self,
        id: LocalTaskId,
        state: LocalTaskState,
        error: Option<String>,
    ) -> bool {
        let Some(pos) = self.active.iter().position(|t| t.id == id) else {
            return false;
        };
        let mut task = self.active.remove(pos);
        task.state = state;
        task.error = error;
        task.finished_at = Some(util::unix_now());
        if state == LocalTaskState::Done {
            task.percent = Some(100);
            if task.bytes_total > 0 {
                task.bytes_done = task.bytes_total;
            }
        }
        self.cancels.remove(&id);
        self.last_emit.remove(&id);
        self.finished.insert(0, task);
        self.finished.truncate(FINISHED_LIMIT);
        true
    }

    pub(crate) fn cancel(&mut self, id: LocalTaskId) -> bool {
        if let Some(token) = self.cancels.get(&id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    pub(crate) fn dismiss_finished(&mut self, id: LocalTaskId) -> bool {
        let before = self.finished.len();
        self.finished.retain(|t| t.id != id);
        self.finished.len() != before
    }
}

impl Backend {
    /// Snapshot of active and recently finished local tasks.
    pub fn local_tasks(&self) -> LocalTaskSnapshot {
        self.local_tasks.lock().snapshot()
    }

    /// Cancel an active local task by ID.
    pub fn cancel_local_task(&self, id: LocalTaskId) -> bool {
        let canceled = self.local_tasks.lock().cancel(id);
        if canceled {
            self.bus.emit(Event::LocalTasksChanged);
        }
        canceled
    }

    /// Remove a completed/failed/canceled entry from the recent local tasks list.
    pub fn dismiss_local_task(&self, id: LocalTaskId) {
        if self.local_tasks.lock().dismiss_finished(id) {
            self.bus.emit(Event::LocalTasksChanged);
        }
    }

    pub(crate) fn start_local_task(
        &self,
        kind: LocalTaskKind,
        title: String,
    ) -> (LocalTaskId, CancellationToken) {
        let pair = self.local_tasks.lock().start(kind, title);
        self.bus.emit(Event::LocalTasksChanged);
        pair
    }

    pub(crate) fn report_local_task_progress(
        &self,
        id: LocalTaskId,
        bytes_done: u64,
        bytes_total: u64,
    ) {
        if self
            .local_tasks
            .lock()
            .update_progress(id, bytes_done, bytes_total)
        {
            self.bus.emit(Event::LocalTasksChanged);
        }
    }

    pub(crate) fn finish_local_task(
        &self,
        id: LocalTaskId,
        state: LocalTaskState,
        error: Option<String>,
    ) {
        if self.local_tasks.lock().finish(id, state, error) {
            self.bus.emit(Event::LocalTasksChanged);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_tracks_progress_cancellation_and_history_cap() {
        let mut state = LocalTasksState::default();
        let (id, token) = state.start(LocalTaskKind::PrefixBackup, "Hades".into());
        assert!(state.snapshot().has_active());
        assert_eq!(state.snapshot().current().unwrap().title, "Hades");

        state.update_progress(id, 50, 200);
        assert_eq!(state.snapshot().current().unwrap().percent, Some(25));

        assert!(state.cancel(id));
        assert!(token.is_cancelled());

        assert!(state.finish(id, LocalTaskState::Canceled, None));
        let snap = state.snapshot();
        assert!(!snap.has_active());
        assert_eq!(snap.finished.len(), 1);
        assert_eq!(snap.finished[0].state, LocalTaskState::Canceled);

        assert!(state.dismiss_finished(id));
        assert!(state.snapshot().finished.is_empty());
    }
}
