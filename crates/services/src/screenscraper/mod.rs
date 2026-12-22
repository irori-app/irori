//! Optional ScreenScraper integration: encrypted user and optional runtime
//! developer credentials via `irori-secrets`, isolated relative-path media
//! index, and non-destructive queued batch downloader.

mod runner;
pub mod store;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use irori_core::process::CancellationToken;
use irori_core::{GameId, GameInfo, Paths, Runner};
use irori_extras::screenscraper::{Client, UserCredentials, UserInfo, set_runtime_dev_credentials};
pub use irori_extras::screenscraper::{
    DevCredentials, ScrapeError, has_embedded_credentials, is_configured, runtime_dev_id,
};
use parking_lot::{Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use serde::{Deserialize, Serialize};

use crate::Backend;
pub use store::{ScreenScraperEntry, ScreenScraperIndex};

fn credentials_file() -> PathBuf {
    Paths::get().config.join("screenscraper.json")
}

fn dev_credentials_file() -> PathBuf {
    Paths::get().config.join("screenscraper_dev.json")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrapeOptions {
    pub videos: bool,
    pub artwork: bool,
    pub details: bool,
    pub replace: bool,
}

impl ScrapeOptions {
    fn merge(&mut self, other: Self) {
        self.videos |= other.videos;
        self.artwork |= other.artwork;
        self.details |= other.details;
        self.replace |= other.replace;
    }
}

impl Default for ScrapeOptions {
    fn default() -> Self {
        Self {
            videos: true,
            artwork: true,
            details: true,
            replace: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrapeProgress {
    pub active: bool,
    pub paused: bool,
    pub done: usize,
    pub total: usize,
    pub quota_reached: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenScraperStatus {
    pub configured: bool,
    pub has_embedded_dev: bool,
    pub custom_dev_id: Option<String>,
    pub username: Option<String>,
    pub user_info: Option<UserInfo>,
}

#[derive(Default)]
pub(super) struct BatchQueue {
    pub(super) items: VecDeque<(GameId, ScrapeOptions)>,
    pub(super) in_batch: HashSet<GameId>,
    pub(super) running: bool,
    pub(super) has_manual: bool,
}

impl BatchQueue {
    /// Enqueue `ids` into the batch without cancelling in-progress work.
    /// Single-item requests jump to the front; batches append to the back.
    /// Returns `(added_count, should_spawn_runner)`.
    pub(super) fn enqueue(
        &mut self,
        ids: Vec<GameId>,
        opts: ScrapeOptions,
        manual: bool,
    ) -> (usize, bool) {
        let prioritize = ids.len() == 1;
        let mut added = 0usize;
        for id in ids {
            if let Some(pos) = self.items.iter().position(|(k, _)| *k == id) {
                if let Some((_, existing)) = self.items.get_mut(pos) {
                    existing.merge(opts);
                }
                if prioritize
                    && pos > 0
                    && let Some(item) = self.items.remove(pos)
                {
                    self.items.push_front(item);
                }
                continue;
            }
            if !self.in_batch.insert(id.clone()) {
                continue;
            }
            if prioritize {
                self.items.push_front((id, opts));
            } else {
                self.items.push_back((id, opts));
            }
            added += 1;
        }
        if manual && (added > 0 || self.running) {
            self.has_manual = true;
        }
        if !self.running && !self.items.is_empty() {
            self.running = true;
            (added, true)
        } else {
            (added, false)
        }
    }

    pub(super) fn pop_next(&mut self) -> Option<(GameId, ScrapeOptions)> {
        self.items.pop_front()
    }

    /// Finish the run if no queued items remain (or unconditionally when `force`
    /// is set after cancellation / quota exhaustion). Returns `Some(has_manual)`
    /// when the runner should exit, or `None` if more work arrived.
    pub(super) fn try_finish(&mut self, force: bool) -> Option<bool> {
        if !force && !self.items.is_empty() {
            return None;
        }
        self.items.clear();
        self.in_batch.clear();
        self.running = false;
        Some(std::mem::take(&mut self.has_manual))
    }
}

#[derive(Default)]
pub(crate) struct State {
    index: RwLock<Option<ScreenScraperIndex>>,
    progress: RwLock<ScrapeProgress>,
    cancel: Mutex<Option<CancellationToken>>,
    user_info: RwLock<Option<UserInfo>>,
    seen_emulated: Mutex<Option<HashSet<GameId>>>,
    dev_loaded: AtomicBool,
    pub(super) queue: Mutex<BatchQueue>,
}

impl State {
    pub(crate) fn set_progress(&self, next: ScrapeProgress) {
        *self.progress.write() = next;
    }

    pub(crate) fn update_progress(&self, f: impl FnOnce(&mut ScrapeProgress)) {
        f(&mut self.progress.write());
    }

    pub(crate) fn read_index(&self) -> RwLockReadGuard<'_, Option<ScreenScraperIndex>> {
        {
            let guard = self.index.read();
            if guard.is_some() {
                return guard;
            }
        }
        let loaded = store::load_index();
        let mut guard = self.index.write();
        if guard.is_none() {
            *guard = Some(loaded);
        }
        RwLockWriteGuard::downgrade(guard)
    }

    fn ensure_index(&self) -> ScreenScraperIndex {
        if let Some(idx) = self.index.read().as_ref() {
            return idx.clone();
        }
        let loaded = store::load_index();
        *self.index.write() = Some(loaded.clone());
        loaded
    }
}

impl Backend {
    /// Kick off one-time loading of any saved custom runtime developer key.
    pub(crate) fn spawn_screenscraper_dev_load(&self) {
        if self.isolated {
            return;
        }
        let b = self.clone();
        drop(self.spawn(async move {
            b.ensure_screenscraper_dev_loaded().await;
        }));
    }

    /// Load any saved custom runtime developer key once per process.
    pub(crate) async fn ensure_screenscraper_dev_loaded(&self) {
        if self.isolated || self.screenscraper.dev_loaded.swap(true, Ordering::AcqRel) {
            return;
        }
        let saved = irori_core::task::spawn_blocking(|| {
            irori_secrets::load::<DevCredentials>(&dev_credentials_file())
        })
        .await
        .ok()
        .flatten();
        if let Some(dev) = saved {
            set_runtime_dev_credentials(Some(dev));
        }
    }

    pub async fn screenscraper_status(&self) -> ScreenScraperStatus {
        self.ensure_screenscraper_dev_loaded().await;
        let configured = is_configured();
        let has_embedded_dev = has_embedded_credentials();
        let custom_dev_id = runtime_dev_id();
        let saved = if self.isolated {
            None
        } else {
            irori_core::task::spawn_blocking(|| {
                irori_secrets::load::<UserCredentials>(&credentials_file())
            })
            .await
            .ok()
            .flatten()
        };
        let username = saved.map(|c| c.username);
        let user_info = self.screenscraper.user_info.read().clone();
        ScreenScraperStatus {
            configured,
            has_embedded_dev,
            custom_dev_id,
            username,
            user_info,
        }
    }

    /// Validate optional custom developer credentials and user account in one
    /// `ssuserInfos.php` call before persisting anything to disk.
    pub async fn screenscraper_connect(
        &self,
        dev: Option<DevCredentials>,
        username: String,
        password: String,
    ) -> Result<UserInfo, ScrapeError> {
        self.ensure_screenscraper_dev_loaded().await;
        let Some(creds) = UserCredentials::new(&username, &password) else {
            return Err(ScrapeError::Unauthorized);
        };
        let info = Client::new()
            .user_infos_with_dev(&creds, dev.as_ref())
            .await?;
        let to_save = creds.clone();
        let dev_to_save = dev.clone();
        irori_core::task::spawn_blocking(move || -> Result<()> {
            if let Some(ref d) = dev_to_save {
                irori_secrets::write_json(&dev_credentials_file(), d)?;
            }
            irori_secrets::write_json(&credentials_file(), &to_save)
        })
        .await
        .map_err(|e| ScrapeError::Http(e.to_string()))?
        .map_err(|e| ScrapeError::Http(e.to_string()))?;
        if let Some(d) = dev {
            set_runtime_dev_credentials(Some(d));
        }
        *self.screenscraper.user_info.write() = Some(info.clone());
        self.settings.update_app(|s| s.screenscraper.enabled = true);
        Ok(info)
    }

    pub async fn screenscraper_login(
        &self,
        username: String,
        password: String,
    ) -> Result<UserInfo, ScrapeError> {
        self.screenscraper_connect(None, username, password).await
    }

    pub async fn screenscraper_forget_dev(&self) {
        if let Err(e) = irori_core::task::spawn_blocking(|| {
            if let Err(err) = std::fs::remove_file(dev_credentials_file())
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::debug!("removing screenscraper dev credentials: {err}");
            }
        })
        .await
        {
            tracing::debug!("screenscraper_forget_dev join failed: {e}");
        }
        set_runtime_dev_credentials(None);
        *self.screenscraper.user_info.write() = None;
    }

    pub async fn screenscraper_logout(&self) {
        if let Err(e) = irori_core::task::spawn_blocking(|| {
            if let Err(err) = std::fs::remove_file(credentials_file())
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::debug!("removing screenscraper credentials: {err}");
            }
        })
        .await
        {
            tracing::debug!("screenscraper_logout join failed: {e}");
        }
        *self.screenscraper.user_info.write() = None;
        self.settings
            .update_app(|s| s.screenscraper.enabled = false);
    }

    pub fn screenscraper_entry(&self, id: &GameId) -> Option<ScreenScraperEntry> {
        let idx = self.screenscraper.ensure_index();
        idx.games.get(&id.key()).cloned()
    }

    pub fn screenscraper_video_for(&self, id: &GameId) -> Option<PathBuf> {
        let rel = self.screenscraper_entry(id)?.video?;
        let p = store::resolve_rel(&rel)?;
        p.is_file().then_some(p)
    }

    pub(crate) async fn screenscraper_save_entry(&self, id: &GameId, entry: ScreenScraperEntry) {
        let key = id.key();
        let next = {
            let mut g = self.screenscraper.index.write();
            let idx = g.get_or_insert_with(store::load_index);
            idx.games.insert(key, entry);
            idx.clone()
        };
        if let Err(e) = irori_core::task::spawn_blocking(move || store::save_index(&next)).await {
            tracing::warn!("saving screenscraper index join failed: {e}");
        }
    }

    pub async fn screenscraper_remove_game(&self, id: GameId) -> Result<()> {
        let app = self.settings.app();
        let key = id.key();
        let next = {
            let mut g = self.screenscraper.index.write();
            let idx = g.get_or_insert_with(store::load_index);
            idx.games.remove(&key);
            idx.clone()
        };
        irori_core::task::spawn_blocking(move || -> Result<()> {
            store::remove_game_dir(&id, &app)?;
            store::save_index(&next)
        })
        .await??;
        self.rebuild_library();
        Ok(())
    }

    pub async fn screenscraper_total_bytes(&self) -> u64 {
        irori_core::task::spawn_blocking(store::total_bytes)
            .await
            .unwrap_or(0)
    }

    pub async fn screenscraper_clear_all(&self) -> Result<()> {
        self.screenscraper_cancel();
        let app = self.settings.app();
        *self.screenscraper.index.write() = Some(ScreenScraperIndex::default());
        irori_core::task::spawn_blocking(move || store::clear_all(&app)).await??;
        self.rebuild_library();
        Ok(())
    }

    /// Start or enqueue a user-initiated ScreenScraper download batch.
    pub async fn screenscraper_start(
        &self,
        ids: Vec<GameId>,
        opts: ScrapeOptions,
    ) -> Result<(), ScrapeError> {
        self.screenscraper_start_inner(ids, opts, true).await
    }

    async fn screenscraper_start_inner(
        &self,
        ids: Vec<GameId>,
        opts: ScrapeOptions,
        manual: bool,
    ) -> Result<(), ScrapeError> {
        self.ensure_screenscraper_dev_loaded().await;
        if !is_configured() {
            return Err(ScrapeError::NotConfigured);
        }
        if ids.is_empty() {
            return Ok(());
        }
        let creds = irori_core::task::spawn_blocking(|| {
            irori_secrets::load::<UserCredentials>(&credentials_file())
        })
        .await
        .ok()
        .flatten()
        .ok_or(ScrapeError::Unauthorized)?;
        let cached = self.screenscraper.user_info.read().clone();
        let info = match cached {
            Some(i) => i,
            None => {
                let i = Client::new().user_infos(&creds).await?;
                *self.screenscraper.user_info.write() = Some(i.clone());
                i
            }
        };
        let (added, should_spawn) = self.screenscraper.queue.lock().enqueue(ids, opts, manual);
        if should_spawn {
            let cancel = CancellationToken::new();
            *self.screenscraper.cancel.lock() = Some(cancel.clone());
            self.screenscraper.set_progress(ScrapeProgress {
                active: true,
                paused: false,
                done: 0,
                total: added,
                quota_reached: false,
            });
            let b = self.clone();
            drop(self.spawn(runner::run_batch(b, creds, info.max_threads, cancel)));
        } else if added > 0 {
            self.screenscraper.update_progress(|p| p.total += added);
            self.bus
                .emit(irori_core::Event::LibraryUpdated(self.library().revision));
        }
        Ok(())
    }

    pub fn screenscraper_cancel(&self) {
        if let Some(c) = self.screenscraper.cancel.lock().take() {
            c.cancel();
        }
        self.screenscraper.queue.lock().items.clear();
    }

    pub fn screenscraper_progress(&self) -> ScrapeProgress {
        self.screenscraper.progress.read().clone()
    }

    /// Seed the known emulated ROM set once startup completes (`mark_stores_ready`)
    /// so existing libraries cause zero startup traffic, then enqueue newly
    /// discovered emulated ROMs on subsequent scans when auto-scrape is active.
    pub(crate) fn maybe_auto_scrape_new_roms(
        &self,
        games: &[Arc<GameInfo>],
        mark_stores_ready: bool,
    ) {
        let new_ids = self.collect_new_emulated_roms(games, mark_stores_ready);
        if new_ids.is_empty()
            || self.isolated
            || !self.is_online()
            || !self.settings.app().screenscraper.auto_scrape_new_roms
            || !self.settings.app().screenscraper.enabled
            || !is_configured()
        {
            return;
        }
        let b = self.clone();
        drop(self.spawn(async move {
            if let Err(e) = b
                .screenscraper_start_inner(new_ids, ScrapeOptions::default(), false)
                .await
            {
                tracing::debug!("auto-scrape new ROMs skipped: {e}");
            }
        }));
    }

    fn collect_new_emulated_roms(
        &self,
        games: &[Arc<GameInfo>],
        mark_stores_ready: bool,
    ) -> Vec<GameId> {
        let current: Vec<GameId> = games
            .iter()
            .filter(|g| g.runner() == Runner::Emulation)
            .map(|g| g.id())
            .collect();
        let mut seen = self.screenscraper.seen_emulated.lock();
        match seen.as_mut() {
            None => {
                if mark_stores_ready || self.stores_ready() {
                    *seen = Some(current.into_iter().collect());
                }
                Vec::new()
            }
            Some(set) => current
                .into_iter()
                .filter(|id| set.insert(id.clone()))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(name: &str) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            runner: Some(Runner::Emulation),
            app_name: name.into(),
            title: name.into(),
            ..Default::default()
        })
    }

    #[test]
    fn first_rom_folder_after_empty_startup_is_detected() {
        crate::tests::isolate_paths();
        let b = Backend::start_headless(|_, _| vec![]).unwrap();
        // Startup finishes with 0 ROMs: seeds seen_emulated as empty set.
        assert!(b.collect_new_emulated_roms(&[], true).is_empty());
        // Adding first ROM folder yields all discovered ROMs immediately.
        let folder1 = vec![rom("mario"), rom("zelda")];
        let added = b.collect_new_emulated_roms(&folder1, false);
        assert_eq!(added.len(), 2);
        // Re-scanning the same folder yields nothing new.
        assert!(b.collect_new_emulated_roms(&folder1, false).is_empty());
        // Adding a second folder yields only the newly discovered ROM.
        let folder2 = vec![rom("mario"), rom("zelda"), rom("metroid")];
        let added2 = b.collect_new_emulated_roms(&folder2, false);
        assert_eq!(added2, vec![GameId::new(Runner::Emulation, "metroid")]);
    }

    #[test]
    fn queue_appends_batches_without_cancelling_and_prioritizes_single_item() {
        let mut q = BatchQueue::default();
        let a = GameId::new(Runner::Emulation, "a");
        let b = GameId::new(Runner::Emulation, "b");
        let c = GameId::new(Runner::Emulation, "c");
        let d = GameId::new(Runner::Emulation, "d");

        let (added, spawn) = q.enqueue(vec![a.clone(), b.clone()], ScrapeOptions::default(), false);
        assert_eq!((added, spawn), (2, true));
        assert!(!q.has_manual);

        // Second folder arrives while first batch is running: appended, no re-spawn.
        let (added2, spawn2) =
            q.enqueue(vec![b.clone(), c.clone()], ScrapeOptions::default(), false);
        assert_eq!((added2, spawn2), (1, false));

        // Single manual item jumps to the front and marks manual.
        let (added3, spawn3) = q.enqueue(vec![d.clone()], ScrapeOptions::default(), true);
        assert_eq!((added3, spawn3), (1, false));
        assert!(q.has_manual);

        let order: Vec<GameId> = std::iter::from_fn(|| q.pop_next().map(|(id, _)| id)).collect();
        assert_eq!(order, vec![d, a, b, c]);
        assert_eq!(q.try_finish(false), Some(true));
        assert!(!q.running);
    }
}
