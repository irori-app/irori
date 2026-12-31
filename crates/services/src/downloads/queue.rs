//! Download queue: up to `iroriMaxConcurrentDownloads` (1..=3, default 2)
//! installs/updates run concurrently, the rest wait in order. The queue
//! survives restarts; interrupted downloads resume where stores left off.

#[path = "state.rs"]
mod state;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use irori_core::{
    CancellationToken, Event, GameId, Notice, NoticeLevel, Outcome, Paths, RemoveArgs, Runner,
    StatusKind, UpdateRequest, util,
};
use irori_settings_schema::OpContext;

pub use state::{
    DownloadItem, DownloadKind, DownloadQueueSnapshot, DownloadQueueView, DownloadState, QueueDisk,
};
pub(crate) use state::{
    QueueState, Running, STOP_GRACE, StopReason, finished_notice, is_install_phase_failure,
    paused_snapshot, split_bandwidth_budget, stop_within,
};

use crate::Backend;
use crate::download_space::{self, SpaceShortfall};

impl Backend {
    pub fn downloads(&self) -> DownloadQueueSnapshot {
        self.downloads.lock().snapshot()
    }

    /// Whether a game is queued, paused, or downloading.
    pub fn is_queued(&self, id: &GameId) -> bool {
        self.downloads.lock().active.iter().any(|i| &i.id == id)
    }

    /// Queue an install. An already-installed game is refused: reinstalling
    /// over a live install would replace its store records (use repair or
    /// modify instead).
    pub fn enqueue_install(
        &self,
        id: GameId,
        title: String,
        request: irori_core::InstallRequest,
        size: u64,
    ) {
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
                user_paused: false,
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

    /// Pause the entire store download queue; running downloads stop and
    /// resume later when [`Self::resume_downloads`] is called.
    pub fn pause_downloads(&self) {
        let mut q = self.downloads.lock();
        q.paused = true;
        for r in q.running.values_mut() {
            r.stop = Some(StopReason::Pause {
                user_initiated: false,
            });
            r.cancel.cancel();
        }
        q.save();
        drop(q);
        self.bus.emit(Event::DownloadQueueChanged);
    }

    /// Resume the store download queue and any individually paused items.
    pub fn resume_downloads(&self) {
        {
            let mut q = self.downloads.lock();
            q.paused = false;
            for item in &mut q.active {
                item.user_paused = false;
                if item.state == DownloadState::Paused
                    && !self.is_extension_download_held(&item.id.runner)
                {
                    item.state = DownloadState::Queued;
                }
            }
            q.save();
        }
        self.bus.emit(Event::DownloadQueueChanged);
        self.downloads_wake.notify_one();
    }

    /// Pause one store download without affecting other active slots.
    pub fn pause_download(&self, id: &GameId) {
        let mut changed = false;
        {
            let mut q = self.downloads.lock();
            if let Some(r) = q.running.get_mut(id) {
                r.stop = Some(StopReason::Pause {
                    user_initiated: true,
                });
                r.cancel.cancel();
                changed = true;
            } else if let Some(item) = q.active.iter_mut().find(|i| &i.id == id)
                && item.state != DownloadState::Paused
            {
                item.state = DownloadState::Paused;
                item.user_paused = true;
                q.save();
                changed = true;
            }
        }
        if changed {
            self.bus.emit(Event::DownloadQueueChanged);
        }
    }

    /// Resume one paused store download without disturbing other active or
    /// individually paused downloads.
    pub fn resume_download(&self, id: &GameId) {
        {
            let mut q = self.downloads.lock();
            let Some(pos) = q.active.iter().position(|i| &i.id == id) else {
                return;
            };
            if q.active[pos].state == DownloadState::Running || q.running.contains_key(id) {
                return;
            }
            if q.paused {
                q.paused = false;
                for item in &mut q.active {
                    if &item.id != id && item.state != DownloadState::Running {
                        item.user_paused = true;
                        item.state = DownloadState::Paused;
                    }
                }
            }
            q.active[pos].user_paused = false;
            if q.active[pos].state == DownloadState::Paused {
                q.active[pos].state = DownloadState::Queued;
            }
            q.save();
        }
        self.bus.emit(Event::DownloadQueueChanged);
        self.downloads_wake.notify_one();
    }

    /// Remove a queued/paused item, or stop one running download without
    /// affecting other active slots. `keep_files` keeps partial files for resume.
    pub fn cancel_download(&self, id: &GameId, keep_files: bool) {
        let mut q = self.downloads.lock();
        if let Some(r) = q.running.get_mut(id) {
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

    /// Move a waiting item to `index` among the waiting items (running items
    /// keep their slots).
    pub fn reorder_download(&self, id: &GameId, index: usize) {
        let mut q = self.downloads.lock();
        if !q.reorder_waiting(id, index) {
            return;
        }
        q.save();
        drop(q);
        self.bus.emit(Event::DownloadQueueChanged);
    }

    /// Move `id` to the front of waiting items and wake the worker without
    /// cancelling other running downloads. Starts immediately if a concurrency
    /// slot is open; otherwise claims the very next freed slot.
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
        let already_installed = self.game(id).is_some_and(|g| g.is_installed);
        {
            let mut q = self.downloads.lock();
            if q.active.iter().any(|i| &i.id == id) {
                return false;
            }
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
                user_paused: false,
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

    /// Event-driven multi-slot download coordinator (`1..=3` concurrent slots).
    pub(crate) async fn download_worker(&self) {
        if !self.stores_ready() {
            let mut rx = self.stores_ready_tx.subscribe();
            if rx.wait_for(|&ready| ready).await.is_err() {
                tracing::debug!("stores_ready channel closed before download_worker started");
                return;
            }
        }
        loop {
            let made_progress = self.admit_and_spawn_slots().await;
            if !made_progress {
                self.downloads_wake.notified().await;
            }
        }
    }

    /// Sequentially admit eligible queued items in strict queue order under
    /// `space_admit_lock` (never holding `self.downloads` across `.await`) and
    /// spawn each admitted slot concurrently onto `irori-io`.
    async fn admit_and_spawn_slots(&self) -> bool {
        let _admit = self.space_admit_lock.lock().await;
        let mut skipped: HashSet<GameId> = HashSet::new();
        let mut made_progress = false;
        loop {
            let limit = self.settings.app().clamped_max_concurrent_downloads();
            let (candidate, admitted_store, paused_changed) = {
                let mut q = self.downloads.lock();
                if q.paused || self.working_offline() || q.running.len() >= limit {
                    (None, Vec::new(), false)
                } else {
                    let q_ref = &mut *q;
                    let steam_running = q_ref.running.keys().any(|id| id.runner == Runner::Steam);
                    let mut paused_changed = false;
                    let mut chosen = None;
                    for item in &mut q_ref.active {
                        if skipped.contains(&item.id)
                            || item.user_paused
                            || q_ref.running.contains_key(&item.id)
                            || !matches!(item.state, DownloadState::Queued | DownloadState::Paused)
                        {
                            continue;
                        }
                        if self.is_extension_download_held(&item.id.runner) {
                            if item.state != DownloadState::Paused {
                                item.state = DownloadState::Paused;
                                paused_changed = true;
                            }
                            continue;
                        }
                        if item.id.runner == Runner::Steam && steam_running {
                            continue;
                        }
                        if self.has_conflicting_game_op(&item.id) {
                            continue;
                        }
                        chosen = Some(item.clone());
                        break;
                    }
                    if paused_changed {
                        q_ref.save();
                    }
                    let admitted = if chosen.is_some() {
                        self.admitted_running_needs(q_ref)
                    } else {
                        Vec::new()
                    };
                    (chosen, admitted, paused_changed)
                }
            };
            if paused_changed && candidate.is_none() {
                self.bus.emit(Event::DownloadQueueChanged);
            }
            let Some(cand) = candidate else {
                break;
            };
            if let Err(shortfall) = self.admit_disk_space(&cand, admitted_store).await {
                self.fail_space_shortfall(&cand, shortfall);
                made_progress = true;
                continue;
            }
            let started = {
                let mut q = self.downloads.lock();
                let q_ref = &mut *q;
                if q_ref.paused || self.working_offline() || q_ref.running.len() >= limit {
                    None
                } else if let Some(item) = q_ref.active.iter_mut().find(|i| {
                    i.id == cand.id
                        && !i.user_paused
                        && !q_ref.running.contains_key(&i.id)
                        && matches!(i.state, DownloadState::Queued | DownloadState::Paused)
                }) {
                    item.state = DownloadState::Running;
                    item.progress = None;
                    item.started_at.get_or_insert(util::unix_now());
                    let item = item.clone();
                    let cancel = CancellationToken::new();
                    let (done, _) = tokio::sync::watch::channel(false);
                    q_ref.running.insert(
                        item.id.clone(),
                        Running {
                            cancel: cancel.clone(),
                            stop: None,
                            done,
                            admitted: true,
                        },
                    );
                    q_ref.save();
                    Some((item, cancel))
                } else {
                    skipped.insert(cand.id.clone());
                    None
                }
            };
            if let Some((item, cancel)) = started {
                made_progress = true;
                self.bus.emit(Event::DownloadQueueChanged);
                self.reconcile_bandwidth_limits();
                let b = self.clone();
                self.spawn(async move {
                    Box::pin(b.run_download(item, cancel)).await;
                });
            }
        }
        made_progress
    }

    fn has_conflicting_game_op(&self, id: &GameId) -> bool {
        self.statuses.get(id).is_some_and(|s| {
            matches!(
                s.kind,
                StatusKind::Playing
                    | StatusKind::Launching
                    | StatusKind::Repairing
                    | StatusKind::Uninstalling
                    | StatusKind::Moving
            )
        })
    }

    fn admitted_running_needs(&self, q: &QueueState) -> Vec<(PathBuf, u64)> {
        q.active
            .iter()
            .filter(|item| q.running.get(&item.id).is_some_and(|r| r.admitted))
            .filter_map(|item| {
                let progress = self
                    .statuses
                    .get(&item.id)
                    .and_then(|s| s.progress)
                    .or(item.progress);
                let path = match &item.kind {
                    DownloadKind::Install(req)
                        if req.installer.is_none() && !req.path.as_os_str().is_empty() =>
                    {
                        req.path.clone()
                    }
                    DownloadKind::Update(_) => self.game(&item.id)?.install_path()?.to_path_buf(),
                    _ => return None,
                };
                let left = download_space::remaining_bytes(item, progress);
                (left > 0).then_some((path, left))
            })
            .collect()
    }

    async fn admit_disk_space(
        &self,
        item: &DownloadItem,
        admitted_store: Vec<(PathBuf, u64)>,
    ) -> Result<(), SpaceShortfall> {
        let DownloadKind::Install(req) = &item.kind else {
            return Ok(());
        };
        if item.download_size == 0 || req.installer.is_some() || req.path.as_os_str().is_empty() {
            return Ok(());
        }
        let progress = self
            .statuses
            .get(&item.id)
            .and_then(|s| s.progress)
            .or(item.progress);
        let needed = download_space::remaining_bytes(item, progress);
        if needed == 0 {
            return Ok(());
        }
        let web_needs = download_space::web_running_needs(&self.web.web_downloads().active);
        let path = req.path.clone();
        #[cfg(test)]
        let probe = self.downloads.lock().disk_probe.clone();
        self.spawn_blocking(move || {
            #[cfg(test)]
            if let Some(probe) = probe {
                return download_space::check_start_space(
                    &path,
                    needed,
                    &admitted_store,
                    &web_needs,
                    |p| probe(p),
                );
            }
            download_space::check_start_space(
                &path,
                needed,
                &admitted_store,
                &web_needs,
                download_space::this_disk,
            )
        })
        .await
        .unwrap_or(Ok(()))
    }

    fn fail_space_shortfall(&self, item: &DownloadItem, shortfall: SpaceShortfall) {
        let needed = util::format_bytes(shortfall.needed);
        let free = util::format_bytes(shortfall.free);
        let err = format!(
            "Not enough free space on {} ({needed} needed with active downloads, {free} free)",
            shortfall.disk_label
        );
        {
            let mut q = self.downloads.lock();
            if let Some(pos) = q
                .active
                .iter()
                .position(|i| i.id == item.id && !q.running.contains_key(&i.id))
            {
                let removed = q.active.remove(pos);
                if q.active.is_empty() {
                    q.paused = false;
                }
                q.finish(removed, DownloadState::Failed, Some(err.clone()));
                q.save();
            } else {
                return;
            }
        }
        self.statuses.clear(&item.id);
        self.bus.notice(
            Notice::new(
                NoticeLevel::Error,
                format!("{} failed to download", item.title),
            )
            .keys(
                "shell.notice.download_failed",
                Some("shell.notice.download_space_short"),
                &[
                    ("title", &item.title),
                    ("disk", &shortfall.disk_label),
                    ("needed", &needed),
                    ("free", &free),
                ],
            )
            .game(item.id.clone()),
        );
        self.bus.emit(Event::DownloadQueueChanged);
        self.queue_ran();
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

        let running = self.downloads.lock().running.remove(&id);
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
            let (after, state, user_paused, error) = match (stop, outcome) {
                _ if held_extension => (After::Paused, DownloadState::Paused, false, None),
                (Some(StopReason::Pause { user_initiated }), _) => {
                    (After::Paused, DownloadState::Paused, user_initiated, None)
                }
                (Some(StopReason::Cancel { keep_files }), _) => (
                    After::Canceled {
                        delete_files: !keep_files,
                    },
                    DownloadState::Canceled,
                    false,
                    None,
                ),
                (None, Outcome::Abort) => (
                    After::Canceled {
                        delete_files: false,
                    },
                    DownloadState::Canceled,
                    false,
                    None,
                ),
                (None, Outcome::Done) => (After::Done, DownloadState::Done, false, None),
                (None, Outcome::Error(e)) => (
                    After::Failed(e.clone()),
                    DownloadState::Failed,
                    false,
                    Some(e),
                ),
            };
            if let Some(p) = pos {
                if state == DownloadState::Paused {
                    q.active[p].state = DownloadState::Paused;
                    q.active[p].user_paused = user_paused;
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
                self.bus.notice(finished_notice(&item));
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
        self.reconcile_bandwidth_limits();
        self.bus.emit(Event::DownloadQueueChanged);
        self.downloads_wake.notify_one();
        self.queue_ran();
    }

    /// Operation context wired to the status registry and shared bandwidth limiter.
    pub fn op_context(&self, id: &GameId, cancel: CancellationToken) -> OpContext {
        let statuses = self.statuses.clone();
        let progress_id = id.clone();
        let step_statuses = self.statuses.clone();
        let step_id = id.clone();
        let limiter = self.rate_limiter.clone();
        OpContext {
            progress: Arc::new(move |p| statuses.progress(&progress_id, p)),
            cancel,
            step: Arc::new(move |s| step_statuses.context(&step_id, s)),
            // "Turn off logs" covers installs, updates and tools too.
            log_file: (!self.settings.app().disable_logs)
                .then(|| Paths::get().operation_log_file(id)),
            settings: Some(Arc::new(self.settings.game(id))),
            rate_limiter: Some(Arc::new(move |n| {
                if n == 0 {
                    limiter.limit()
                } else {
                    limiter.reserve(n).as_nanos().min(u64::MAX as u128) as u64
                }
            })),
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
