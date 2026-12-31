//! Download queue state, snapshot, and pure ordering/prioritization transitions.

use std::collections::HashMap;
use std::future::Future;
use std::ops::{Deref, DerefMut};
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use std::sync::Arc;
use std::time::Duration;

use irori_core::{CancellationToken, GameId, Notice, NoticeLevel, Paths, util};
use irori_core_io::json_store;
pub use irori_services_userdata::service_types::downloads::{
    DownloadItem, DownloadKind, DownloadQueueView, DownloadState, QueueDisk,
};
pub(crate) use irori_services_userdata::service_types::downloads::{
    is_install_phase_failure, paused_snapshot, split_bandwidth_budget,
};
use serde::{Deserialize, Serialize};

use crate::PowerAction;
use crate::download_power::{PowerCountdown, WhenDone};

const FINISHED_LIMIT: usize = 100;

#[cfg(test)]
pub(crate) type DiskProbeFn =
    Arc<dyn Fn(&Path) -> Option<(String, Option<u64>, Option<u64>)> + Send + Sync>;

/// Read-only view of the store download queue for the UI.
#[derive(Debug, Clone, Default)]
pub struct DownloadQueueSnapshot {
    pub view: DownloadQueueView,
    /// What the computer does once the queue is done (this run only).
    pub when_done: Option<PowerAction>,
    /// The countdown to it, once the queue is done.
    pub countdown: Option<PowerCountdown>,
}

impl Deref for DownloadQueueSnapshot {
    type Target = DownloadQueueView;

    fn deref(&self) -> &Self::Target {
        &self.view
    }
}

impl DerefMut for DownloadQueueSnapshot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.view
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct QueueState {
    pub(crate) active: Vec<DownloadItem>,
    pub(crate) finished: Vec<DownloadItem>,
    pub(crate) paused: bool,
    #[serde(skip)]
    pub(crate) running: HashMap<GameId, Running>,
    /// Never written: a forgotten "power off" must not outlive the run.
    #[serde(skip)]
    pub(crate) when_done: WhenDone,
    #[cfg(test)]
    #[serde(skip)]
    pub(crate) disk_probe: Option<DiskProbeFn>,
}

pub(crate) struct Running {
    pub(crate) cancel: CancellationToken,
    /// Why the run was interrupted.
    pub(crate) stop: Option<StopReason>,
    /// Signaled once `run_download` finishes tearing down this download.
    pub(crate) done: tokio::sync::watch::Sender<bool>,
    /// True once disk-space admission succeeded and transfer began.
    pub(crate) admitted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopReason {
    Pause { user_initiated: bool },
    Cancel { keep_files: bool },
}

fn file() -> std::path::PathBuf {
    Paths::get().state_dir().join("downloads.json")
}

impl QueueState {
    pub(crate) fn load() -> Self {
        Self::load_from(&file())
    }

    pub(crate) fn load_from(path: &std::path::Path) -> Self {
        let mut s: QueueState = json_store::read_or_default(path);
        for item in &mut s.active {
            if item.state == DownloadState::Running {
                item.state = DownloadState::Queued;
            }
        }
        if s.active.is_empty() {
            s.paused = false;
        }
        s
    }

    pub(crate) fn save(&self) {
        if let Err(e) = json_store::write(&file(), self) {
            tracing::error!("saving download queue: {e:#}");
        }
    }

    pub(crate) fn snapshot(&self) -> DownloadQueueSnapshot {
        DownloadQueueSnapshot {
            view: DownloadQueueView {
                active: self.active.clone(),
                finished: self.finished.clone(),
                paused: self.paused,
            },
            when_done: self.when_done.choice,
            countdown: self.when_done.countdown(),
        }
    }

    pub(crate) fn finish(
        &mut self,
        mut item: DownloadItem,
        state: DownloadState,
        error: Option<String>,
    ) {
        item.state = state;
        item.user_paused = false;
        item.error = error;
        item.finished_at = Some(util::unix_now());
        item.progress = None;
        self.finished.insert(0, item);
        self.finished.truncate(FINISHED_LIMIT);
    }

    /// Move `id` to `index` among the non-running waiting items, leaving all
    /// running items undisturbed.
    pub(crate) fn reorder_waiting(&mut self, id: &GameId, index: usize) -> bool {
        let Some(pos) = self.active.iter().position(|i| &i.id == id) else {
            return false;
        };
        if self.active[pos].state == DownloadState::Running || self.running.contains_key(id) {
            return false;
        }
        let item = self.active.remove(pos);
        let mut waiting_seen = 0usize;
        let mut insert_at = self.active.len();
        for (ix, existing) in self.active.iter().enumerate() {
            if existing.state == DownloadState::Running {
                continue;
            }
            if waiting_seen == index {
                insert_at = ix;
                break;
            }
            waiting_seen += 1;
        }
        self.active.insert(insert_at, item);
        true
    }

    /// Move `id` to the front of waiting items and make it eligible to run
    /// without cancelling any currently running downloads.
    pub(crate) fn prioritize(&mut self, id: &GameId) -> bool {
        let Some(pos) = self.active.iter().position(|i| &i.id == id) else {
            return false;
        };
        if self.active[pos].state == DownloadState::Running || self.running.contains_key(id) {
            return false;
        }
        if self.paused {
            self.paused = false;
            for item in &mut self.active {
                if &item.id != id && item.state != DownloadState::Running {
                    item.user_paused = true;
                    item.state = DownloadState::Paused;
                }
            }
        }
        let mut item = self.active.remove(pos);
        item.user_paused = false;
        if item.state == DownloadState::Paused {
            item.state = DownloadState::Queued;
        }
        let insert_at = self
            .active
            .iter()
            .position(|i| i.state != DownloadState::Running)
            .unwrap_or(self.active.len());
        self.active.insert(insert_at, item);
        true
    }
}

/// How long a pause or cancel waits for the store to stop on its own.
pub(crate) const STOP_GRACE: Duration = Duration::from_secs(15);

/// Run `work` until it finishes, or until `grace` after `cancel` fired. A
/// store that misses the cancel (stuck fetching a manifest, a request with no
/// timeout) must not hold up the whole queue; dropping the future stops it.
pub(crate) async fn stop_within<T>(
    work: impl Future<Output = T>,
    cancel: &CancellationToken,
    grace: Duration,
) -> Option<T> {
    tokio::select! {
        biased;
        result = work => Some(result),
        () = async {
            cancel.cancelled().await;
            tokio::time::sleep(grace).await;
        } => None,
    }
}

/// The notice of a finished install or update: what it was, and how big
/// when the store said.
pub(crate) fn finished_notice(item: &DownloadItem) -> Notice {
    let (verb, key) = match item.kind {
        DownloadKind::Install(_) => ("installed", "shell.notice.installed"),
        DownloadKind::Update(_) => ("updated", "shell.notice.updated"),
    };
    let notice = Notice::new(NoticeLevel::Success, format!("{} {verb}", item.title));
    let notice = if item.download_size > 0 {
        let size = util::format_bytes(item.download_size);
        notice.keys(
            key,
            Some("shell.notice.ready_to_play_size"),
            &[("title", &item.title), ("size", &size)],
        )
    } else {
        notice.keys(
            key,
            Some("shell.notice.ready_to_play"),
            &[("title", &item.title)],
        )
    };
    notice.game(item.id.clone())
}
