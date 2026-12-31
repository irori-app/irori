//! Optional ScreenScraper integration: encrypted user and optional runtime
//! developer credentials via `irori-secrets`, isolated relative-path media
//! index, and non-destructive queued batch downloader.

mod jobs;
mod runner;
pub use jobs::{Candidate, Review, RomMedia};
pub mod store;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use irori_core::{CancellationToken, GameId, GameInfo, Paths, Runner};
use irori_extras::screenscraper::{Client, UserCredentials, UserInfo, set_runtime_dev_credentials};
pub use irori_extras::screenscraper::{
    DevCredentials, ScrapeError, has_embedded_credentials, is_configured, runtime_dev_id,
};
use parking_lot::{Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use serde::{Deserialize, Serialize};

use crate::MetadataService;
pub use store::{ScreenScraperEntry, ScreenScraperIndex};

fn credentials_file() -> PathBuf {
    Paths::get().config.join("screenscraper.json")
}

fn dev_credentials_file() -> PathBuf {
    Paths::get().config.join("screenscraper_dev.json")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
            videos: false,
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
    #[serde(default)]
    pub needs_login: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenScraperStatus {
    pub configured: bool,
    pub has_embedded_dev: bool,
    pub custom_dev_id: Option<String>,
    pub username: Option<String>,
    pub user_info: Option<UserInfo>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct BatchQueue {
    skipped: HashSet<String>,
    approved: std::collections::HashMap<String, u64>,
    reviews: VecDeque<Review>,
    failed: Vec<(GameId, ScrapeOptions)>,
    paused: bool,
    retry_at: u64,
    quota: bool,
    login_required: bool,
    connected_once: bool,
    offered: bool,
    recent: Vec<GameId>,
    #[serde(skip)]
    failures: u32,
    pub(super) items: VecDeque<(GameId, ScrapeOptions)>,
    pub(super) in_batch: HashSet<GameId>,
    #[serde(skip)]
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

    #[cfg(test)]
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
    importing: Mutex<HashSet<GameId>>,
    dev_loaded: AtomicBool,
    writer: Mutex<()>,
    wake: tokio::sync::Notify,
    pub(super) queue: Mutex<BatchQueue>,
}

impl State {
    fn set_progress(&self, next: ScrapeProgress) {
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
}

impl MetadataService {
    /// Kick off one-time loading of any saved custom runtime developer key.
    pub fn spawn_screenscraper_dev_load(&self) {
        if self.isolated {
            return;
        }
        let b = self.clone();
        drop(self.spawn(async move {
            b.ensure_screenscraper_dev_loaded().await;
        }));
    }

    /// Load any saved custom runtime developer key once per process.
    async fn ensure_screenscraper_dev_loaded(&self) {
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
        let username = saved
            .filter(|_| !self.screenscraper_progress().needs_login)
            .map(|c| c.username);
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
        self.connect_media(dev, username, password, self.screenscraper_options().videos)
            .await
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
        self.screenscraper_cancel();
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

    pub fn screenscraper_video_for(&self, id: &GameId) -> Option<PathBuf> {
        let rel = self.screenscraper_entry(id)?.video?;
        let p = store::resolve_rel(&rel)?;
        p.is_file().then_some(p)
    }

    /// Resolved path to a downloaded ScreenScraper PDF manual for `id`, if present on disk.
    pub fn screenscraper_manual_for(&self, id: &GameId) -> Option<PathBuf> {
        let rel = self.screenscraper_entry(id)?.manual?;
        let p = store::resolve_rel(&rel)?;
        p.is_file().then_some(p)
    }

    /// On-demand 1-click ScreenScraper manual download for a single game.
    /// Returns `Ok(Some(path))` when a valid PDF manual was saved (or already exists),
    /// or `Ok(None)` when ScreenScraper has no manual for this game.
    pub async fn fetch_screenscraper_manual(&self, id: &GameId) -> Result<Option<PathBuf>> {
        if let Some(existing) = self.screenscraper_manual_for(id) {
            return Ok(Some(existing));
        }
        if !self.is_online() {
            anyhow::bail!("Cannot download manuals while offline");
        }
        self.ensure_screenscraper_dev_loaded().await;
        let creds = jobs::credentials()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let client = Client::new();
        self.fetch_screenscraper_manual_with_client(id, &client, &creds)
            .await
    }

    pub(crate) async fn fetch_screenscraper_manual_with_client(
        &self,
        id: &GameId,
        client: &Client,
        creds: &UserCredentials,
    ) -> Result<Option<PathBuf>> {
        let game = self
            .game(id)
            .ok_or_else(|| anyhow::anyhow!("Game not found in library"))?;
        let query = runner::rom_query(&game).await;
        let approved = self
            .screenscraper
            .queue
            .lock()
            .approved
            .get(&id.key())
            .copied();
        let rec = if let Some(key) = approved {
            client.by_id(creds, key).await
        } else {
            let found = match client.game_infos(creds, &query).await {
                Ok(rec) => Some(rec),
                Err(ScrapeError::NotFound) => None,
                Err(e) => return Err(e.into()),
            };
            if let Some(rec) = found
                .filter(|r| r.verified && query.system_id.is_none_or(|sys| r.system == Some(sys)))
            {
                Ok(rec)
            } else {
                let records = match client
                    .search_games(creds, &game.title, query.system_id)
                    .await
                {
                    Ok(v) => v,
                    Err(ScrapeError::NotFound) => return Ok(None),
                    Err(e) => return Err(e.into()),
                };
                let choices = jobs::candidates(&records);
                let Some(key) = runner::unique_title(&choices, &game.title, query.system_id) else {
                    return Ok(None);
                };
                client.by_id(creds, key).await
            }
        }
        .map_err(anyhow::Error::from)?;
        let Some(url) = rec.media.manual.as_deref() else {
            return Ok(None);
        };
        let rel = store::game_dir_rel(id)
            .join("manual.pdf")
            .to_string_lossy()
            .into_owned();
        let dest = store::root().join(&rel);
        let cancel = CancellationToken::new();
        client
            .download_atomic(url, &dest, &cancel)
            .await
            .map_err(anyhow::Error::from)?;
        let check_path = dest.clone();
        let valid_pdf = self
            .spawn_blocking(move || crate::manuals::validate_manual_path(&check_path))
            .await
            .map_err(anyhow::Error::from)
            .and_then(|r| r);
        match valid_pdf {
            Ok((_, crate::manuals::ManualKind::Pdf, _)) => {
                let mut entry = self.screenscraper_entry(id).unwrap_or_default();
                entry.manual = Some(rel);
                self.screenscraper_save_entry(id, entry)
                    .await
                    .map_err(anyhow::Error::from)?;
                Ok(Some(dest))
            }
            Ok(_) | Err(_) => {
                if let Err(e) = tokio::fs::remove_file(&dest).await {
                    tracing::debug!(
                        "cleaning up invalid manual download {}: {e}",
                        dest.display()
                    );
                }
                anyhow::bail!("Downloaded ScreenScraper manual was not a valid PDF file");
            }
        }
    }

    pub(crate) async fn screenscraper_save_entry(
        &self,
        id: &GameId,
        entry: ScreenScraperEntry,
    ) -> Result<(), ScrapeError> {
        let mut next = self.screenscraper.read_index().clone().unwrap_or_default();
        next.games.insert(id.key(), entry);
        let next = irori_core::task::spawn_blocking(move || store::save_index(&next).map(|_| next))
            .await
            .map_err(|e| ScrapeError::Http(e.to_string()))?
            .map_err(|e| ScrapeError::Http(e.to_string()))?;
        *self.screenscraper.index.write() = Some(next);
        Ok(())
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
        self.schedule_media(ids, opts, manual);
        Ok(())
    }

    pub fn screenscraper_progress(&self) -> ScrapeProgress {
        self.screenscraper.progress.read().clone()
    }

    pub fn maybe_auto_scrape_new_roms(&self, games: &[Arc<GameInfo>], mark_stores_ready: bool) {
        let mut new_ids = self.collect_new_emulated_roms(games, mark_stores_ready);
        {
            let importing = self.screenscraper.importing.lock();
            new_ids.retain(|id| !importing.contains(id));
        }
        if self.isolated || !(mark_stores_ready || self.stores_ready()) {
            return;
        }
        let app = self.settings.app();
        if !app.screenscraper.enabled {
            return;
        }
        if mark_stores_ready {
            // Existing installations have already connected. Only resume saved work.
            self.screenscraper.queue.lock().connected_once = true;
            self.start_rom_sync();
        }
        if !new_ids.is_empty() && app.screenscraper.auto_scrape_new_roms {
            self.schedule_media(new_ids, self.screenscraper_options(), false);
        }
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

/// Scoped to a single folder submission. Dropping a failed import releases
/// its reservation without changing preferences or persisted exclusions.
pub struct RomImport {
    backend: MetadataService,
    ids: Vec<GameId>,
}
impl RomImport {
    pub fn finish(&self, added: &[GameId], find_art: bool, videos: Option<bool>) {
        let added: HashSet<_> = added.iter().collect();
        let ids: Vec<_> = self
            .ids
            .iter()
            .filter(|id| added.contains(id))
            .cloned()
            .collect();
        if ids.is_empty() {
            return;
        }
        if let Some(seen) = self.backend.screenscraper.seen_emulated.lock().as_mut() {
            seen.extend(ids.iter().cloned());
        }
        match (find_art, videos) {
            (false, _) => self.backend.skip_import_media(&ids),
            (true, Some(videos))
                if self.backend.settings.app().screenscraper.enabled && !self.backend.isolated =>
            {
                self.backend.schedule_media(
                    ids,
                    ScrapeOptions {
                        videos,
                        ..Default::default()
                    },
                    false,
                );
            }
            _ => {}
        }
    }
}
impl Drop for RomImport {
    fn drop(&mut self) {
        let mut importing = self.backend.screenscraper.importing.lock();
        for id in &self.ids {
            importing.remove(id);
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
    fn folder_import_reserves_only_new_games_and_releases_failed_items() {
        crate::tests::isolate_paths();
        let b = crate::MetadataService::start_headless(|_, _| vec![]).unwrap();
        b.collect_new_emulated_roms(&[], true);
        let a = GameId::new(Runner::Emulation, "picked");
        let other = GameId::new(Runner::Emulation, "other");
        {
            let batch = b.begin_rom_import(vec![a.clone(), other.clone()]);
            assert_eq!(b.screenscraper.importing.lock().len(), 2);
            batch.finish(std::slice::from_ref(&a), false, None);
        }
        assert!(b.screenscraper.importing.lock().is_empty());
        assert!(b.skip_media(&a.key()));
        assert!(!b.skip_media(&other.key()));
        assert_eq!(
            b.collect_new_emulated_roms(&[rom("picked"), rom("other")], false),
            vec![other]
        );
    }

    #[test]
    fn first_rom_folder_after_empty_startup_is_detected() {
        crate::tests::isolate_paths();
        let b = crate::MetadataService::start_headless(|_, _| vec![]).unwrap();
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
