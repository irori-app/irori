//! Bounded 64 MiB on-disk LRU cache for HLS lead segments (`init` + first
//! playable chunk only, ~1.5 MB per game) under `<cache>/trailer-lead/`.
//!
//! Storing only the first playable segment (never full trailers) lets even a
//! cold restart of Irori decode frame 1 in ~0.25 s while keeping disk usage
//! strictly capped.

use std::io::{BufWriter, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use irori_core::Paths;
use sha2::{Digest as _, Sha256};

use crate::stream::SegmentPayload;

const MAX_DISK_CACHE_BYTES: u64 = 64 * 1024 * 1024;
/// Never persist a single segment larger than 8 MiB.
const MAX_SINGLE_LEAD_BYTES: usize = 8 * 1024 * 1024;
/// Prune disk budget every N writes to avoid scanning the directory on every write.
const PRUNE_EVERY_WRITES: u64 = 8;
/// Minimum age before refreshing a cached lead segment's mtime on read so
/// repeated plays do not incur write-handle/metadata syscalls on every hit.
const TOUCH_MIN_AGE: Duration = Duration::from_secs(60 * 60);
/// Minimum age before deleting an orphaned `.tmp` file during pruning so
/// concurrent active writers are never unlinked.
const STALE_TMP_AGE: Duration = Duration::from_secs(10 * 60);

static WRITE_COUNT: AtomicU64 = AtomicU64::new(0);
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn cache_dir() -> PathBuf {
    Paths::get().cache.join("trailer-lead")
}

/// Stable filename key derived from the segment URL with rotating query
/// parameters (e.g. Steam's `?t=...`) stripped.
pub(crate) fn cache_key(url: &str) -> String {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    let digest = Sha256::digest(base.as_bytes());
    hex::encode(digest)
}

fn entry_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{}.seg", cache_key(url)))
}

/// Read a previously cached lead segment from disk off the async executor.
pub(crate) async fn read_lead(url: &str) -> Option<SegmentPayload> {
    let path = entry_path(&cache_dir(), url);
    irori_core::task::spawn_blocking(move || read_lead_sync_with_touch_age(&path, TOUCH_MIN_AGE))
        .await
        .ok()
        .flatten()
}

pub(crate) fn read_lead_sync_with_touch_age(
    path: &Path,
    touch_min_age: Duration,
) -> Option<SegmentPayload> {
    let mut file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let len = usize::try_from(meta.len()).ok()?;
    if len == 0 || len > MAX_SINGLE_LEAD_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(len);
    file.read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let mtime = meta.modified().ok();
    // Drop the read handle before opening a write handle for `set_modified`
    // (Windows requires `FILE_WRITE_ATTRIBUTES` via `.write(true)`).
    drop(file);
    let now = SystemTime::now();
    if mtime.is_some_and(|t| now.duration_since(t).is_ok_and(|age| age >= touch_min_age))
        && let Err(err) = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|f| f.set_modified(now))
    {
        tracing::debug!("HLS lead cache mtime refresh skipped: {err}");
    }
    Some(SegmentPayload::from_vec(bytes))
}

/// Atomically persist a lead segment to disk and periodically enforce the
/// 64 MiB LRU budget.
pub(crate) fn spawn_write_lead(url: String, data: SegmentPayload) {
    if data.is_empty() || data.len() > MAX_SINGLE_LEAD_BYTES {
        return;
    }
    let dir = cache_dir();
    let should_prune = WRITE_COUNT
        .fetch_add(1, Ordering::Relaxed)
        .is_multiple_of(PRUNE_EVERY_WRITES);
    irori_core::task::spawn(async move {
        let res = irori_core::task::spawn_blocking(move || {
            write_lead_payload_sync(&dir, &url, &data, MAX_DISK_CACHE_BYTES, should_prune)
        })
        .await;
        match res {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::debug!("HLS lead disk cache write skipped: {err}"),
            Err(err) => tracing::debug!("HLS lead disk cache task failed: {err}"),
        }
    });
}

#[cfg(test)]
pub(crate) fn write_lead_sync(
    dir: &Path,
    url: &str,
    data: &[u8],
    budget_bytes: u64,
    prune: bool,
) -> std::io::Result<()> {
    write_lead_payload_sync(
        dir,
        url,
        &SegmentPayload::from_slice(data),
        budget_bytes,
        prune,
    )
}

pub(crate) fn write_lead_payload_sync(
    dir: &Path,
    url: &str,
    data: &SegmentPayload,
    budget_bytes: u64,
    prune: bool,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let final_path = entry_path(dir, url);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(
        "{}.{}.{seq}.tmp",
        cache_key(url),
        std::process::id()
    ));
    let write_res = (|| -> std::io::Result<()> {
        let file = std::fs::File::create(&tmp_path)?;
        let mut writer = BufWriter::new(file);
        data.try_for_each_slice(|slice| writer.write_all(slice))?;
        writer.flush()
    })();
    if let Err(err) = write_res {
        if let Err(rm_err) = std::fs::remove_file(&tmp_path) {
            tracing::debug!("HLS lead cache tmp cleanup failed: {rm_err}");
        }
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp_path, &final_path) {
        if let Err(rm_err) = std::fs::remove_file(&tmp_path) {
            tracing::debug!("HLS lead cache tmp cleanup failed: {rm_err}");
        }
        return Err(err);
    }
    if prune {
        prune_dir_to_budget_with_tmp_age(dir, budget_bytes, STALE_TMP_AGE);
    }
    Ok(())
}

pub(crate) fn prune_dir_to_budget_with_tmp_age(
    dir: &Path,
    budget_bytes: u64,
    stale_tmp_age: Duration,
) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total = 0u64;
    for entry in read_dir.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str());
        if ext == Some("tmp") {
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
                && let Ok(mtime) = meta.modified()
                && now
                    .duration_since(mtime)
                    .is_ok_and(|age| age >= stale_tmp_age)
                && let Err(err) = std::fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::debug!("removing stale HLS temp {}: {err}", path.display());
            }
            continue;
        }
        if ext != Some("seg") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        files.push((path, len, mtime));
    }
    if total <= budget_bytes {
        return;
    }
    // Evict oldest modified files first until within budget.
    files.sort_by_key(|(_, _, mtime)| *mtime);
    for (path, len, _) in files {
        if total <= budget_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}
