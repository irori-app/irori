// SPDX-License-Identifier: GPL-3.0-or-later
//! Concurrent TACT file/object download workers, periodic CASC flushing, and
//! background CASC verification/damaged-key handoff.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use irori_tact::Key;
use irori_tact::blte;
use irori_tact::store::{ShortKey, Store, short_key};
use tokio::task::JoinSet;

use crate::error::{Error, Result, TargetPlatform};
use crate::installer::cdn::{CdnClient, ObjectPlace, check_cancel, write_atomic};
use crate::installer::commit::{find_missing_files, mark_executable_if_needed};
use crate::installer::retry::wait_next_or_cancel;
use crate::installer::{InstallPhase, InstallProgress, PlannedFile, PlannedObject, stream};
use crate::product_config::find_case_insensitive;

/// Flush the CASC store every 512 MiB of newly written object data.
const CASC_FLUSH_INTERVAL_BYTES: u64 = 512 * 1024 * 1024;

/// Process-local handoff of damaged CASC keys discovered by read-only
/// `verify_install` so an immediately following `install_or_update` repair
/// pass drops and re-downloads them without re-scanning disk.
static VERIFIED_DAMAGED: OnceLock<Mutex<HashMap<PathBuf, HashSet<ShortKey>>>> = OnceLock::new();

fn damaged_cache() -> &'static Mutex<HashMap<PathBuf, HashSet<ShortKey>>> {
    VERIFIED_DAMAGED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn store_cache_key(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

pub(crate) fn record_damaged_keys(dir: &Path, keys: Vec<ShortKey>) {
    let key = store_cache_key(dir);
    let mut map = damaged_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if keys.is_empty() {
        map.remove(&key);
    } else {
        map.insert(key, keys.into_iter().collect());
    }
}

pub(crate) fn take_recorded_damaged_keys(dir: &Path) -> HashSet<ShortKey> {
    let key = store_cache_key(dir);
    damaged_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&key)
        .unwrap_or_default()
}

pub(crate) struct ProgressTracker {
    pub bytes_done: AtomicU64,
    pub bytes_total: u64,
    pub items_done: AtomicUsize,
    pub items_total: usize,
}

impl ProgressTracker {
    pub(crate) fn snapshot(&self, phase: InstallPhase) -> InstallProgress {
        InstallProgress {
            phase,
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            bytes_total: self.bytes_total,
            files_done: self.items_done.load(Ordering::Relaxed),
            files_total: self.items_total,
        }
    }
}

pub(crate) struct DownloadCtx {
    pub root: PathBuf,
    pub cdn: CdnClient,
    pub places: Arc<HashMap<Key, ObjectPlace>>,
    pub archives: Arc<Vec<Key>>,
    pub platform: TargetPlatform,
    pub concurrency: usize,
    pub progress: Arc<ProgressTracker>,
}

pub(crate) async fn verify_casc_objects<F>(
    store_dir: &Path,
    objects: &[PlannedObject],
    cancel: &AtomicBool,
    on_progress: &Arc<F>,
) -> Result<usize>
where
    F: Fn(InstallProgress) + Send + Sync,
{
    let dir = store_dir.to_path_buf();
    let opened = tokio::task::spawn_blocking(move || Store::open(&dir))
        .await
        .map_err(|e| Error::format("verify worker", format!("store open failed: {e}")))?;
    let store = match opened {
        Ok(store) => Arc::new(store),
        Err(irori_tact::Error::DamagedIndex { .. }) => {
            // Read-only verify must not delete `.idx`; report all objects needing repair.
            return Ok(objects.len());
        }
        Err(err) => return Err(Error::Tact(err)),
    };
    let absent = objects
        .iter()
        .filter(|obj| !store.contains(&obj.encoding_key))
        .count();

    let total_objects = objects.len();
    let damaged = verify_store_blocking(Arc::clone(&store), cancel, |done, total| {
        on_progress(InstallProgress {
            phase: InstallPhase::Verifying,
            bytes_done: done,
            bytes_total: total,
            files_done: 0,
            files_total: total_objects,
        });
    })
    .await?;
    let damaged_planned = objects
        .iter()
        .filter(|obj| {
            store.contains(&obj.encoding_key)
                && damaged.binary_search(&short_key(&obj.encoding_key)).is_ok()
        })
        .count();
    record_damaged_keys(store_dir, damaged);
    Ok(absent.saturating_add(damaged_planned))
}

pub(crate) async fn verify_store_blocking<P>(
    store: Arc<Store>,
    cancel: &AtomicBool,
    on_progress: P,
) -> Result<Vec<ShortKey>>
where
    P: Fn(u64, u64),
{
    let task_cancel = Arc::new(AtomicBool::new(cancel.load(Ordering::Relaxed)));
    let task_cancel_bg = Arc::clone(&task_cancel);
    let bytes_done = Arc::new(AtomicU64::new(0));
    let bytes_total = Arc::new(AtomicU64::new(0));
    let done_bg = Arc::clone(&bytes_done);
    let total_bg = Arc::clone(&bytes_total);
    let mut handle = tokio::task::spawn_blocking(move || {
        store.verify(&mut |done, total| {
            if task_cancel_bg.load(Ordering::Relaxed) {
                return false;
            }
            done_bg.store(done, Ordering::Relaxed);
            total_bg.store(total, Ordering::Relaxed);
            !task_cancel_bg.load(Ordering::Relaxed)
        })
    });
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    let mut last_done = 0u64;
    let damaged = loop {
        tokio::select! {
            res = &mut handle => {
                break res.map_err(|e| Error::format("verify worker", format!("verify task failed: {e}")))?;
            }
            _ = tick.tick() => {
                if cancel.load(Ordering::Relaxed) {
                    task_cancel.store(true, Ordering::Relaxed);
                }
                let done = bytes_done.load(Ordering::Relaxed);
                let total = bytes_total.load(Ordering::Relaxed);
                if done != last_done && total > 0 {
                    last_done = done;
                    on_progress(done, total);
                }
            }
        }
    };
    check_cancel(Some(cancel))?;
    let total = bytes_total.load(Ordering::Relaxed);
    if total > 0 {
        on_progress(bytes_done.load(Ordering::Relaxed), total);
    }
    Ok(damaged)
}

pub(crate) async fn find_missing_files_async(
    root: &Path,
    files: &[PlannedFile],
    cancel: &AtomicBool,
) -> Result<Vec<PlannedFile>> {
    let task_cancel = Arc::new(AtomicBool::new(cancel.load(Ordering::Relaxed)));
    let task_cancel_bg = Arc::clone(&task_cancel);
    let root = root.to_path_buf();
    let files = files.to_vec();
    let mut handle =
        tokio::task::spawn_blocking(move || find_missing_files(&root, &files, &task_cancel_bg));
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    loop {
        tokio::select! {
            res = &mut handle => {
                return res
                    .map_err(|e| Error::format("installer worker", format!("scan task failed: {e}")))?;
            }
            _ = tick.tick() => {
                if cancel.load(Ordering::Relaxed) {
                    task_cancel.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

async fn drain_one_task<F>(
    active: &mut JoinSet<Result<()>>,
    cancel: &AtomicBool,
    task_cancel: &AtomicBool,
    progress: &ProgressTracker,
    on_progress: &Arc<F>,
    written: &mut usize,
) -> Result<()>
where
    F: Fn(InstallProgress) + Send + Sync,
{
    let Some(joined) = wait_next_or_cancel(active, Some(cancel), task_cancel).await? else {
        return Ok(());
    };
    match joined {
        Ok(Ok(())) => {
            *written += 1;
            on_progress(progress.snapshot(InstallPhase::Downloading));
            Ok(())
        }
        Ok(Err(err)) => {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            Err(err)
        }
        Err(join_err) => {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            Err(Error::format(
                "installer worker",
                format!("download task failed: {join_err}"),
            ))
        }
    }
}

pub(crate) async fn download_missing_files<F>(
    ctx: &DownloadCtx,
    missing: &[PlannedFile],
    cancel: &AtomicBool,
    on_progress: &Arc<F>,
) -> Result<usize>
where
    F: Fn(InstallProgress) + Send + Sync,
{
    let task_cancel = Arc::new(AtomicBool::new(cancel.load(Ordering::Relaxed)));
    let mut active: JoinSet<Result<()>> = JoinSet::new();
    let mut written = 0usize;
    for file in missing.iter().cloned() {
        if check_cancel(Some(cancel)).is_err() {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            return Err(Error::Cancelled);
        }
        while active.len() >= ctx.concurrency {
            drain_one_task(
                &mut active,
                cancel,
                &task_cancel,
                &ctx.progress,
                on_progress,
                &mut written,
            )
            .await?;
        }
        let cdn = ctx.cdn.clone();
        let places = Arc::clone(&ctx.places);
        let archives = Arc::clone(&ctx.archives);
        let root = ctx.root.clone();
        let platform = ctx.platform;
        let progress = Arc::clone(&ctx.progress);
        let flag = Arc::clone(&task_cancel);
        active.spawn(async move {
            let place = places.get(&file.encoding_key).copied();
            let dest = find_case_insensitive(&root, &file.relative_path);
            let streamed = if let Some(p) = place
                && p.size > stream::STREAM_THRESHOLD
                && file.size > stream::STREAM_THRESHOLD
            {
                stream::stream_plain_file(&cdn, &file, &dest, p, &archives, platform, Some(&flag))
                    .await?
            } else {
                false
            };
            if !streamed {
                let blte_bytes = cdn
                    .fetch_blte_object(&file.encoding_key, place, &archives, Some(&flag))
                    .await?;
                let keys = cdn.key_ring().clone();
                let rel = file.relative_path.clone();
                let ckey = file.content_key;
                let file_size = file.size;
                tokio::task::spawn_blocking(move || -> Result<()> {
                    let decoded = blte::decode_with_keys(&blte_bytes, file_size, &keys)?;
                    ckey.verify(rel.to_string_lossy(), &decoded)?;
                    write_atomic(&dest, &decoded)?;
                    mark_executable_if_needed(&dest, &rel, platform);
                    Ok(())
                })
                .await
                .map_err(|e| {
                    Error::format("installer worker", format!("write task failed: {e}"))
                })??;
            }
            progress.bytes_done.fetch_add(file.size, Ordering::Relaxed);
            progress.items_done.fetch_add(1, Ordering::Relaxed);
            Ok::<(), Error>(())
        });
    }

    while !active.is_empty() {
        drain_one_task(
            &mut active,
            cancel,
            &task_cancel,
            &ctx.progress,
            on_progress,
            &mut written,
        )
        .await?;
    }
    Ok(written)
}

pub(crate) async fn download_missing_objects<F>(
    ctx: &DownloadCtx,
    store: &Arc<Store>,
    missing: &[PlannedObject],
    cancel: &AtomicBool,
    on_progress: &Arc<F>,
) -> Result<usize>
where
    F: Fn(InstallProgress) + Send + Sync,
{
    let task_cancel = Arc::new(AtomicBool::new(cancel.load(Ordering::Relaxed)));
    let unsaved = Arc::new(AtomicU64::new(0));
    let mut active: JoinSet<Result<()>> = JoinSet::new();
    let mut written = 0usize;
    for obj in missing.iter().copied() {
        if check_cancel(Some(cancel)).is_err() {
            task_cancel.store(true, Ordering::Relaxed);
            active.abort_all();
            return Err(Error::Cancelled);
        }
        while active.len() >= ctx.concurrency {
            drain_one_task(
                &mut active,
                cancel,
                &task_cancel,
                &ctx.progress,
                on_progress,
                &mut written,
            )
            .await?;
        }
        let cdn = ctx.cdn.clone();
        let places = Arc::clone(&ctx.places);
        let archives = Arc::clone(&ctx.archives);
        let store = Arc::clone(store);
        let progress = Arc::clone(&ctx.progress);
        let flag = Arc::clone(&task_cancel);
        let unsaved = Arc::clone(&unsaved);
        active.spawn(async move {
            let place = places.get(&obj.encoding_key).copied();
            let downloaded_len = if let Some(p) = place
                && p.size > stream::STREAM_THRESHOLD
                && let Some(streamed_len) = stream::stream_casc_object(
                    &cdn,
                    &store,
                    &obj.encoding_key,
                    p,
                    &archives,
                    Some(&flag),
                )
                .await?
            {
                streamed_len
            } else {
                let bytes = cdn
                    .fetch_blte_object(&obj.encoding_key, place, &archives, Some(&flag))
                    .await?;
                let len = bytes.len() as u64;
                let store_write = Arc::clone(&store);
                let key = obj.encoding_key;
                tokio::task::spawn_blocking(move || store_write.write(&key, &bytes))
                    .await
                    .map_err(|e| {
                        Error::format("CASC worker", format!("write task failed: {e}"))
                    })??;
                len
            };

            let prev = unsaved.fetch_add(downloaded_len, Ordering::Relaxed);
            if prev.saturating_add(downloaded_len) >= CASC_FLUSH_INTERVAL_BYTES
                && unsaved.swap(0, Ordering::Relaxed) >= CASC_FLUSH_INTERVAL_BYTES
            {
                let flush_store = Arc::clone(&store);
                tokio::task::spawn_blocking(move || flush_store.flush())
                    .await
                    .map_err(|e| {
                        Error::format("CASC flush", format!("flush task failed: {e}"))
                    })??;
            }

            progress
                .bytes_done
                .fetch_add(downloaded_len, Ordering::Relaxed);
            progress.items_done.fetch_add(1, Ordering::Relaxed);
            Ok::<(), Error>(())
        });
    }

    while !active.is_empty() {
        drain_one_task(
            &mut active,
            cancel,
            &task_cancel,
            &ctx.progress,
            on_progress,
            &mut written,
        )
        .await?;
    }
    Ok(written)
}
