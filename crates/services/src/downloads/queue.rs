//! Download queue: one install/update runs at a time, the rest wait in order.
//! The queue survives restarts; an interrupted download resumes (stores
//! continue partial downloads).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use irori_core::{
    CancellationToken, Event, GameId, GameInfo, InstallProgress, InstallRequest, Notice,
    NoticeLevel, Outcome, Paths, RemoveArgs, Runner, StatusKind, UpdateRequest, util,
};
use irori_core_io::json_store;
pub use irori_services_userdata::service_types::downloads::{
    DownloadItem, DownloadKind, DownloadState,
};
use irori_settings_schema::OpContext;
use serde::{Deserialize, Serialize};

use crate::download_power::{PowerCountdown, WhenDone};
use crate::{Backend, PowerAction};

const FINISHED_LIMIT: usize = 100;

/// Read-only view for the UI.
#[derive(Debug, Clone, Default)]
pub struct DownloadQueueSnapshot {
    /// Running or paused item first, then queued items in order.
    pub active: Vec<DownloadItem>,
    /// Most recent first.
    pub finished: Vec<DownloadItem>,
    pub paused: bool,
    /// What the computer does once the queue is done (this run only).
    pub when_done: Option<PowerAction>,
    /// The countdown to it, once the queue is done.
    pub countdown: Option<PowerCountdown>,
}

impl DownloadQueueSnapshot {
    pub fn current(&self) -> Option<&DownloadItem> {
        self.active
            .first()
            .filter(|i| matches!(i.state, DownloadState::Running | DownloadState::Paused))
    }

    /// Where a waiting item stands in line, from 1: the place it takes once
    /// the running download is done. A paused download is first in line;
    /// the running one, and games not in the queue, have none.
    pub fn queue_place(&self, id: &GameId) -> Option<usize> {
        let ix = self.active.iter().position(|i| &i.id == id)?;
        let running = usize::from(
            self.active
                .first()
                .is_some_and(|i| i.state == DownloadState::Running),
        );
        (ix + 1).checked_sub(running).filter(|place| *place > 0)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct QueueState {
    pub(crate) active: Vec<DownloadItem>,
    finished: Vec<DownloadItem>,
    pub(crate) paused: bool,
    #[serde(skip)]
    pub(crate) running: Option<Running>,
    /// Never written: a forgotten "power off" must not outlive the run.
    #[serde(skip)]
    pub(crate) when_done: WhenDone,
}

pub(crate) struct Running {
    pub(crate) id: GameId,
    pub(crate) cancel: CancellationToken,
    /// Why the run was interrupted.
    pub(crate) stop: Option<StopReason>,
    /// Signaled once `run_download` finishes tearing down this download.
    pub(crate) done: tokio::sync::watch::Sender<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopReason {
    Pause,
    Cancel { keep_files: bool },
}

fn paused_snapshot(progress: InstallProgress) -> InstallProgress {
    InstallProgress {
        percent: progress.percent,
        bytes_done: progress.bytes_done,
        bytes_total: progress.bytes_total,
        ..Default::default()
    }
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

    fn snapshot(&self) -> DownloadQueueSnapshot {
        DownloadQueueSnapshot {
            active: self.active.clone(),
            finished: self.finished.clone(),
            paused: self.paused,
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
        item.error = error;
        item.finished_at = Some(util::unix_now());
        item.progress = None;
        self.finished.insert(0, item);
        self.finished.truncate(FINISHED_LIMIT);
    }

    /// Put `id` at the front of `active`, unpause the queue, and pause any
    /// other running download so the worker switches to `id` next.
    fn prioritize(&mut self, id: &GameId) -> bool {
        let Some(pos) = self.active.iter().position(|i| &i.id == id) else {
            return false;
        };
        if pos == 0 && !self.paused && self.running.as_ref().is_some_and(|r| &r.id == id) {
            return false;
        }
        if pos > 0 {
            let item = self.active.remove(pos);
            self.active.insert(0, item);
        }
        self.paused = false;
        if let Some(r) = self.running.as_mut()
            && &r.id != id
        {
            r.stop = Some(StopReason::Pause);
            r.cancel.cancel();
        }
        true
    }
}

impl Backend {
    pub fn downloads(&self) -> DownloadQueueSnapshot {
        self.downloads.lock().snapshot()
    }

    /// Whether a game is queued or downloading.
    pub fn is_queued(&self, id: &GameId) -> bool {
        self.downloads.lock().active.iter().any(|i| &i.id == id)
    }

    /// Queue an install. An already-installed game is refused: reinstalling
    /// over a live install would replace its store records (use repair or
    /// modify instead).
    pub fn enqueue_install(&self, id: GameId, title: String, request: InstallRequest, size: u64) {
        if self.game(&id).is_some_and(|g| g.is_installed) {
            tracing::warn!("refusing to install {id}: already installed");
            self.bus.notice(
                Notice::new(
                    NoticeLevel::Warning,
                    format!("{title} is already installed"),
                )
                .keys("shell.notice.already_installed", None, &[("title", &title)])
                .game(id),
            );
            return;
        }
        self.enqueue(id, title, DownloadKind::Install(request), size);
    }

    pub fn enqueue_update(&self, id: GameId, title: String, request: UpdateRequest) {
        self.enqueue(id, title, DownloadKind::Update(request), 0);
    }

    fn enqueue(&self, id: GameId, title: String, kind: DownloadKind, size: u64) {
        {
            let mut q = self.downloads.lock();
            if q.active.iter().any(|i| i.id == id) {
                return;
            }
            // Work again: the computer stays on until this is done too.
            q.when_done.stop_countdown();
            q.active.push(DownloadItem {
                id: id.clone(),
                title,
                kind,
                state: DownloadState::Queued,
                added_at: util::unix_now(),
                started_at: None,
                finished_at: None,
                download_size: size,
                error: None,
                progress: None,
            });
            q.save();
        }
        self.statuses.set(&id, StatusKind::Queued);
        self.bus.emit(Event::DownloadQueueChanged);
        self.downloads_wake.notify_one();
    }

    /// Queue updates for every installed game with one available (from the
    /// update set computed by the last refresh).
    pub async fn enqueue_all_updates(&self) {
        for id in self.updates().iter() {
            if self.settings.game(id).ignore_game_updates {
                continue;
            }
            let title = self
                .game(id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| id.app_name.to_string());
            self.enqueue_update(id.clone(), title, UpdateRequest::default());
        }
    }

    /// Pause the queue; the running download stops and resumes later.
    pub fn pause_downloads(&self) {
        let mut q = self.downloads.lock();
        q.paused = true;
        if let Some(r) = q.running.as_mut() {
            r.stop = Some(StopReason::Pause);
            r.cancel.cancel();
        }
        q.save();
        drop(q);
        self.bus.emit(Event::DownloadQueueChanged);
    }

    pub fn resume_downloads(&self) {
        {
            let mut q = self.downloads.lock();
            q.paused = false;
            q.save();
        }
        self.bus.emit(Event::DownloadQueueChanged);
        self.downloads_wake.notify_one();
    }

    /// Remove a queued item, or stop the running one. `keep_files` keeps the
    /// partial download so a later install can resume it.
    pub fn cancel_download(&self, id: &GameId, keep_files: bool) {
        let mut q = self.downloads.lock();
        if let Some(r) = q.running.as_mut().filter(|r| &r.id == id) {
            r.stop = Some(StopReason::Cancel { keep_files });
            r.cancel.cancel();
            return;
        }
        if let Some(pos) = q.active.iter().position(|i| &i.id == id) {
            let item = q.active.remove(pos);
            if q.active.is_empty() {
                q.paused = false;
            }
            let install = matches!(item.kind, DownloadKind::Install(_));
            q.finish(item, DownloadState::Canceled, None);
            q.save();
            drop(q);
            self.statuses.clear(id);
            self.bus.emit(Event::DownloadQueueChanged);
            // A paused download, or one a restart left waiting, may have
            // written files already: they go as a running one's would.
            if install && !keep_files {
                let b = self.clone();
                let id = id.clone();
                self.spawn(async move { b.discard_partial_install(&id).await });
            }
        }
    }

    /// Delete what a canceled install wrote. The store finds its folder (a
    /// GOG install keeps it as pending); a game the store has installed is
    /// never touched.
    async fn discard_partial_install(&self, id: &GameId) {
        let Some(store) = self.store(&id.runner) else {
            return;
        };
        if store.game(&id.app_name).is_some_and(|g| g.is_installed) {
            return;
        }
        let args = RemoveArgs {
            delete_files: true,
            ..Default::default()
        };
        if let Err(e) = store.uninstall(&id.app_name, args).await {
            tracing::debug!("nothing to clean up after canceling {id}: {e:#}");
        }
    }

    /// Move a queued item to `index` within the waiting items (the running item
    /// keeps its place).
    pub fn reorder_download(&self, id: &GameId, index: usize) {
        let mut q = self.downloads.lock();
        let first_movable = usize::from(q.running.is_some() && !q.active.is_empty());
        let Some(pos) = q.active.iter().position(|i| &i.id == id) else {
            return;
        };
        if pos < first_movable {
            return;
        }
        let item = q.active.remove(pos);
        let target = (index + first_movable).min(q.active.len());
        q.active.insert(target, item);
        q.save();
        drop(q);
        self.bus.emit(Event::DownloadQueueChanged);
    }

    /// Move `id` to the front of the active queue and start downloading it now.
    /// If another item is running, it pauses cleanly (retaining its committed
    /// progress) and drops to the top of the waiting list.
    pub fn prioritize_download(&self, id: &GameId) {
        let mut q = self.downloads.lock();
        if !q.prioritize(id) {
            return;
        }
        q.save();
        drop(q);
        self.bus.emit(Event::DownloadQueueChanged);
        self.downloads_wake.notify_one();
    }

    pub fn clear_finished_downloads(&self) {
        let mut q = self.downloads.lock();
        q.finished.clear();
        q.save();
        drop(q);
        self.bus.emit(Event::DownloadQueueChanged);
    }

    /// Queue a failed download of `id` again, as it was asked for. `false`
    /// when its last download didn't fail (or is no longer in the history).
    pub fn retry_download(&self, id: &GameId) -> bool {
        // Check library state before locking the queue to keep lock order
        // consistent with `enqueue_install`.
        let already_installed = self.game(id).is_some_and(|g| g.is_installed);
        {
            let mut q = self.downloads.lock();
            if q.active.iter().any(|i| &i.id == id) {
                return false;
            }
            // Most recent first: a later success makes the failure moot.
            let Some(failed) = q
                .finished
                .iter()
                .find(|i| &i.id == id)
                .filter(|i| i.state == DownloadState::Failed)
            else {
                return false;
            };
            if matches!(failed.kind, DownloadKind::Install(_)) && already_installed {
                return false;
            }
            let item = failed.clone();
            let download_size = match item.kind {
                DownloadKind::Install(_) => item.download_size,
                DownloadKind::Update(_) => 0,
            };
            q.finished.retain(|i| &i.id != id);
            q.when_done.stop_countdown();
            q.active.push(DownloadItem {
                id: item.id,
                title: item.title,
                kind: item.kind,
                state: DownloadState::Queued,
                added_at: util::unix_now(),
                started_at: None,
                finished_at: None,
                download_size,
                error: None,
                progress: None,
            });
            q.save();
        }
        self.statuses.set(id, StatusKind::Queued);
        self.bus.emit(Event::DownloadQueueChanged);
        self.downloads_wake.notify_one();
        true
    }

    pub fn remove_finished_download(&self, id: &GameId) {
        let mut q = self.downloads.lock();
        q.finished.retain(|i| &i.id != id);
        q.save();
        drop(q);
        self.bus.emit(Event::DownloadQueueChanged);
    }

    pub(crate) async fn download_worker(&self) {
        if !self.stores_ready() {
            let mut rx = self.stores_ready_tx.subscribe();
            if rx.wait_for(|&ready| ready).await.is_err() {
                tracing::debug!("stores_ready channel closed before download_worker started");
                return;
            }
        }
        loop {
            let (next, paused_changed) = {
                let mut q = self.downloads.lock();
                // Working offline holds the queue; switching back wakes it.
                if q.paused || q.running.is_some() || self.working_offline() {
                    (None, false)
                } else {
                    let mut paused_changed = false;
                    let mut chosen = None;
                    for item in &mut q.active {
                        if !matches!(item.state, DownloadState::Queued | DownloadState::Paused) {
                            continue;
                        }
                        if self.is_extension_download_held(&item.id.runner) {
                            if item.state != DownloadState::Paused {
                                item.state = DownloadState::Paused;
                                paused_changed = true;
                            }
                            continue;
                        }
                        item.state = DownloadState::Running;
                        item.progress = None;
                        item.started_at.get_or_insert(util::unix_now());
                        let item = item.clone();
                        let cancel = CancellationToken::new();
                        let (done, _) = tokio::sync::watch::channel(false);
                        q.running = Some(Running {
                            id: item.id.clone(),
                            cancel: cancel.clone(),
                            stop: None,
                            done,
                        });
                        chosen = Some((item, cancel));
                        break;
                    }
                    if chosen.is_some() || paused_changed {
                        q.save();
                    }
                    (chosen, paused_changed)
                }
            };
            if paused_changed && next.is_none() {
                self.bus.emit(Event::DownloadQueueChanged);
            }
            match next {
                Some((item, cancel)) => {
                    self.bus.emit(Event::DownloadQueueChanged);
                    self.reconcile_bandwidth_limits();
                    self.run_download(item, cancel).await;
                    self.reconcile_bandwidth_limits();
                    self.queue_ran();
                }
                None => self.downloads_wake.notified().await,
            }
        }
    }

    async fn run_download(&self, item: DownloadItem, cancel: CancellationToken) {
        let id = item.id.clone();
        let kind = match item.kind {
            DownloadKind::Install(_) => StatusKind::Installing,
            DownloadKind::Update(_) => StatusKind::Updating,
        };
        self.statuses.set(&id, kind);

        let ctx = self.op_context(&id, cancel.clone());
        let prefetch_ctx = ctx.clone();
        let mut held_extension = false;
        let work = async {
            let outcome = match self.store(&id.runner) {
                None if self.is_extension_download_held(&id.runner) => {
                    held_extension = true;
                    Ok(Outcome::Abort)
                }
                None => Err(anyhow::anyhow!("{} is not available", id.runner)),
                Some(store) => match &item.kind {
                    DownloadKind::Install(_)
                        if store.game(&id.app_name).is_some_and(|g| g.is_installed) =>
                    {
                        Ok(Outcome::Error(format!(
                            "{} is already installed",
                            item.title
                        )))
                    }
                    DownloadKind::Install(req) => store.install(&id.app_name, req, ctx).await,
                    DownloadKind::Update(req) => store.update(&id.app_name, req, ctx).await,
                },
            };
            if matches!(outcome, Ok(Outcome::Done)) && !self.isolated && !cancel.is_cancelled() {
                Box::pin(self.prefetch_for_install(&id, &prefetch_ctx)).await;
            }
            outcome
        };
        let result = match stop_within(work, &cancel, STOP_GRACE).await {
            Some(result) => result,
            None => {
                tracing::warn!("{id} did not stop within {STOP_GRACE:?} of being asked; dropped");
                Ok(Outcome::Abort)
            }
        };

        let running = self.downloads.lock().running.take();
        let (stop, done_tx) = match running {
            Some(r) => (r.stop, Some(r.done)),
            None => (None, None),
        };
        let outcome = match result {
            Ok(o) => o,
            Err(e) => Outcome::Error(format!("{e:#}")),
        };

        enum After {
            Paused,
            Canceled { delete_files: bool },
            Done,
            Failed(String),
        }
        let paused_progress = self
            .statuses
            .get(&id)
            .and_then(|s| s.progress)
            .map(paused_snapshot);
        let after = {
            let mut q = self.downloads.lock();
            let pos = q.active.iter().position(|i| i.id == id);
            let (after, state, error) = match (stop, outcome) {
                _ if held_extension => (After::Paused, DownloadState::Paused, None),
                (Some(StopReason::Pause), _) => (After::Paused, DownloadState::Paused, None),
                (Some(StopReason::Cancel { keep_files }), _) => (
                    After::Canceled {
                        delete_files: !keep_files,
                    },
                    DownloadState::Canceled,
                    None,
                ),
                (None, Outcome::Abort) => (
                    After::Canceled {
                        delete_files: false,
                    },
                    DownloadState::Canceled,
                    None,
                ),
                (None, Outcome::Done) => (After::Done, DownloadState::Done, None),
                (None, Outcome::Error(e)) => {
                    (After::Failed(e.clone()), DownloadState::Failed, Some(e))
                }
            };
            if let Some(p) = pos {
                if state == DownloadState::Paused {
                    q.active[p].state = DownloadState::Paused;
                    q.active[p].progress = paused_progress;
                } else {
                    let it = q.active.remove(p);
                    if q.active.is_empty() {
                        q.paused = false;
                    }
                    q.finish(it, state, error);
                }
            }
            q.save();
            after
        };

        match after {
            After::Paused => self.statuses.set(&id, StatusKind::Queued),
            After::Canceled { delete_files } => {
                self.statuses.clear(&id);
                if delete_files && matches!(item.kind, DownloadKind::Install(_)) {
                    self.discard_partial_install(&id).await;
                }
            }
            After::Done => {
                self.statuses.clear(&id);
                self.forget_update(&id);
                self.bus.emit(Event::LibraryChanged(id.runner.clone()));
                let game = self.store(&id.runner).and_then(|s| s.game(&id.app_name));
                self.bus.notice(match game {
                    Some(game) if starts_an_installer(&game) => installer_notice(&item),
                    _ => finished_notice(&item),
                });
                if matches!(item.kind, DownloadKind::Install(_)) {
                    self.after_install(&id).await;
                }
            }
            After::Failed(err) => {
                let last_step = self.statuses.get(&id).and_then(|s| s.context);
                self.statuses.clear(&id);
                let (verb, key) = if is_install_phase_failure(&item.kind, last_step.as_deref()) {
                    ("failed to install", "shell.notice.install_failed")
                } else {
                    ("failed to download", "shell.notice.download_failed")
                };
                self.bus.notice(
                    Notice::new(NoticeLevel::Error, format!("{} {verb}", item.title))
                        .keys(key, None, &[("title", &item.title)])
                        .message(err)
                        .game(id.clone()),
                );
            }
        }
        if let Some(done) = done_tx {
            done.send_replace(true);
        }
        self.bus.emit(Event::DownloadQueueChanged);
    }

    /// Operation context wired to the status registry.
    pub fn op_context(&self, id: &GameId, cancel: CancellationToken) -> OpContext {
        let statuses = self.statuses.clone();
        let progress_id = id.clone();
        let step_statuses = self.statuses.clone();
        let step_id = id.clone();
        OpContext {
            progress: Arc::new(move |p| statuses.progress(&progress_id, p)),
            cancel,
            step: Arc::new(move |s| step_statuses.context(&step_id, s)),
            // "Turn off logs" covers installs, updates and tools too.
            log_file: (!self.settings.app().disable_logs)
                .then(|| Paths::get().operation_log_file(id)),
            settings: Some(Arc::new(self.settings.game(id))),
        }
    }
}

/// How long a pause or cancel waits for the store to stop on its own.
const STOP_GRACE: Duration = Duration::from_secs(15);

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

/// Split a total download speed cap (`0` = unlimited) across the native `depot`
/// engine and `aria2c` so their combined throughput stays within `1x` cap.
pub(crate) fn split_bandwidth_budget(
    total_cap: u64,
    depot_active: bool,
    aria2_active: bool,
) -> (u64, u64) {
    if total_cap == 0 {
        return (0, 0);
    }
    if depot_active && aria2_active {
        let depot = (total_cap / 2).max(1);
        let aria2 = total_cap.saturating_sub(depot).max(1);
        (depot, aria2)
    } else {
        (total_cap, total_cap)
    }
}

/// Whether a failed download-queue operation had already moved past
/// downloading into installing/extracting/running an installer.
fn is_install_phase_failure(kind: &DownloadKind, last_step: Option<&str>) -> bool {
    if !matches!(kind, DownloadKind::Install(_)) {
        return false;
    }
    let Some(step) = last_step.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let lower = step.to_ascii_lowercase();
    !lower.starts_with("download")
        && !lower.starts_with("fetch")
        && !lower.starts_with("checking")
        && !lower.starts_with("verif")
        && !lower.starts_with("prepar")
}

/// Whether all a finished download brought is a setup program, by its name. A
/// store runs its own installers; only games listed as added ones are left
/// with it as their program (a PC game from RomM, say).
fn starts_an_installer(game: &GameInfo) -> bool {
    let Some(install) = game.install.as_ref() else {
        return false;
    };
    let name = Path::new(&install.executable)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    game.runner() == Runner::Sideload
        && name.ends_with(".exe")
        && ["setup", "install"].iter().any(|word| name.contains(word))
}

/// The notice of a finished download that still has to be installed by hand.
fn installer_notice(item: &DownloadItem) -> Notice {
    Notice::new(
        NoticeLevel::Warning,
        format!("{} comes with an installer", item.title),
    )
    .keys(
        "shell.notice.pc_installer",
        Some("shell.notice.pc_installer_message"),
        &[("title", &item.title)],
    )
    .game(item.id.clone())
}

/// The notice of a finished install or update: what it was, and how big
/// when the store said.
fn finished_notice(item: &DownloadItem) -> Notice {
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

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
