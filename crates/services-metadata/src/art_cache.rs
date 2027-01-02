//! The size cap of the art cache on disk (`iroriArtCacheLimit`, in MiB; 0 =
//! no cap): the downloaded originals (`<cache>/images/orig`) and the
//! thumbnails and backdrops cut from them (`<cache>/images/thumbs`), all of
//! which the art store downloads or cuts again when they are shown.
//!
//! Files are grouped by the art they belong to (the digest of its address,
//! which starts every file name), and whole groups go, least recently used
//! first, until the cache fits. Art shown since Irori started is never
//! removed: the art store notes it ([`note_used`]) and each trim first dates
//! its files to now, so "recently used" survives restarts without touching a
//! file on the UI thread. The trim rides the backend's periodic tick, at most
//! every few hours; nothing runs for it otherwise.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use once_cell::sync::Lazy;
use parking_lot::Mutex;

pub mod ambient;
pub mod aspects;
pub mod encode;
mod icon;
pub mod notify;
pub mod paths;
pub mod physical;
pub mod pipeline;
#[cfg(test)]
mod pipeline_tests;
mod steam_icons;

pub use ambient::{Ambient, AmbientBlur, dominant_color};

use crate::MetadataService;

/// How often the cache is measured and trimmed.
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How long after start the first trim waits, so it never competes with the
/// first screens' art.
const FIRST_AFTER: Duration = Duration::from_secs(10 * 60);
/// Minimum age before deleting crash-orphaned `.tmp` files during trim.
const STALE_TMP_AGE: Duration = Duration::from_secs(10 * 60);
/// Minimum age before refreshing an in-use group's mtime via `set_modified`.
const TOUCH_MIN_AGE: Duration = Duration::from_secs(60 * 60);

/// Digests of the art shown since Irori started.
static IN_USE: Lazy<Mutex<HashSet<String>>> = Lazy::new(Default::default);
/// When Irori started, then when the cache was last trimmed.
static LAST: Lazy<Mutex<Instant>> = Lazy::new(|| Mutex::new(Instant::now()));
/// Whether a trim has run since start.
static TRIMMED: Mutex<bool> = parking_lot::const_mutex(false);

/// Whether an art fetch or decode error is likely permanent for the current
/// session (HTTP 400/403/404/410, invalid image data, missing local file)
/// rather than a transient timeout, rate limit (429), 5xx, or socket reset.
pub fn is_permanent_art_error(err: &anyhow::Error) -> bool {
    for cause in err.chain() {
        if let Some(req_err) = cause.downcast_ref::<reqwest::Error>() {
            if let Some(status) = req_err.status() {
                let code = status.as_u16();
                return !(code == 408 || code == 429 || status.is_server_error());
            }
            if req_err.is_timeout() || req_err.is_connect() || req_err.is_body() {
                return false;
            }
        }
        if let Some(io_err) = cause.downcast_ref::<std::io::Error>() {
            return !matches!(
                io_err.kind(),
                std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::Interrupted
                    | std::io::ErrorKind::WouldBlock
            );
        }
        if cause.downcast_ref::<image::ImageError>().is_some() {
            return true;
        }
    }
    true
}

/// Note that the art with this digest (`irori_core::paths::art_digest`) is
/// shown, so a trim keeps it. Cheap; called by the art store as art becomes
/// ready.
pub fn note_used(digest: &str) {
    let mut used = IN_USE.lock();
    if !used.contains(digest) {
        used.insert(digest.to_string());
    }
}

/// The art that belongs to one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtGroup {
    pub digest: String,
    pub files: Vec<PathBuf>,
    pub bytes: u64,
    /// The latest a file of it was written or touched.
    pub used: SystemTime,
}

/// What a trim did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrimReport {
    pub before: u64,
    pub removed_bytes: u64,
    pub removed_groups: usize,
}

/// The digest a cache file belongs to: its name up to the first `-` or `.`
/// (`<digest>`, `<digest>-480.jpg`, `<digest>-ambient.rgb`). `None` for a
/// name that isn't one of the art store's (a `.tmp` sibling, a stray file).
fn digest_of(name: &str) -> Option<&str> {
    if name.ends_with(".tmp") {
        return None;
    }
    let digest = name.split(['-', '.']).next()?;
    (digest.len() == 24 && digest.bytes().all(|b| b.is_ascii_hexdigit())).then_some(digest)
}

/// Scan `orig/` and `thumbs/` in a single pass, optionally sweeping stale
/// `.tmp` files and unread legacy ambient files while grouping live art.
fn scan_art_dirs(images: &Path, sweep: Option<(SystemTime, Duration)>) -> (Vec<ArtGroup>, u64) {
    let mut by_digest: HashMap<String, ArtGroup> = HashMap::new();
    let mut reclaimed = 0u64;
    for folder in ["orig", "thumbs"] {
        let Ok(entries) = std::fs::read_dir(images.join(folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if let Some((now, stale_tmp_age)) = sweep {
                let is_tmp = name_str.ends_with(".tmp");
                let is_legacy = folder == "thumbs" && paths::is_legacy_ambient_file(name_str);
                if is_legacy
                    || (is_tmp
                        && meta
                            .modified()
                            .ok()
                            .and_then(|t| now.duration_since(t).ok())
                            .is_some_and(|age| age >= stale_tmp_age))
                {
                    let path = entry.path();
                    match std::fs::remove_file(&path) {
                        Ok(()) => reclaimed = reclaimed.saturating_add(meta.len()),
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            tracing::debug!("removing orphan {}: {e}", path.display());
                        }
                        Err(_) => {}
                    }
                    continue;
                }
            }
            let Some(digest) = digest_of(name_str) else {
                continue;
            };
            let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let group = by_digest
                .entry(digest.to_string())
                .or_insert_with(|| ArtGroup {
                    digest: digest.to_string(),
                    files: Vec::new(),
                    bytes: 0,
                    used: SystemTime::UNIX_EPOCH,
                });
            group.files.push(entry.path());
            group.bytes += meta.len();
            group.used = group.used.max(used);
        }
    }
    (by_digest.into_values().collect(), reclaimed)
}

/// The art store's files under `images` (its `orig` and `thumbs` folders),
/// grouped by the art they belong to. Reads the disk.
#[cfg(test)]
pub(crate) fn groups(images: &Path) -> Vec<ArtGroup> {
    scan_art_dirs(images, None).0
}

/// The groups to remove so the rest fits in `limit` bytes: least recently
/// used first, never one in `keep`. When the art in use alone is over the
/// limit, every other group goes and the cache stays over it.
pub(crate) fn plan(groups: &[ArtGroup], limit: u64, keep: &HashSet<String>) -> Vec<usize> {
    let mut total: u64 = groups.iter().map(|g| g.bytes).sum();
    if total <= limit {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..groups.len())
        .filter(|i| !keep.contains(&groups[*i].digest))
        .collect();
    irori_core::util::sort_by(&mut order, |a, b| {
        let (a, b) = (&groups[*a], &groups[*b]);
        a.used.cmp(&b.used).then_with(|| b.bytes.cmp(&a.bytes))
    });
    let mut out = Vec::new();
    for i in order {
        if total <= limit {
            break;
        }
        total -= groups[i].bytes;
        out.push(i);
    }
    out
}

/// Sweep stale `.tmp` / legacy ambient files, date stale in-use groups to now,
/// then remove the least recently used art until `images` fits in `limit` bytes.
pub(crate) fn trim(images: &Path, limit: u64, keep: &HashSet<String>) -> TrimReport {
    trim_with_ages(images, limit, keep, STALE_TMP_AGE, TOUCH_MIN_AGE)
}

fn trim_with_ages(
    images: &Path,
    limit: u64,
    keep: &HashSet<String>,
    stale_tmp_age: Duration,
    touch_min_age: Duration,
) -> TrimReport {
    let now = SystemTime::now();
    let (mut found, orphan_bytes) = scan_art_dirs(images, Some((now, stale_tmp_age)));
    for group in found.iter_mut().filter(|g| keep.contains(&g.digest)) {
        let needs_touch = now
            .duration_since(group.used)
            .is_ok_and(|age| age >= touch_min_age);
        if !needs_touch {
            continue;
        }
        for file in &group.files {
            let touched = std::fs::File::options()
                .write(true)
                .open(file)
                .and_then(|f| f.set_modified(now));
            if let Err(e) = touched {
                tracing::debug!("dating {}: {e}", file.display());
            }
        }
        group.used = now;
    }
    let mut report = TrimReport {
        before: orphan_bytes.saturating_add(found.iter().map(|g| g.bytes).sum::<u64>()),
        removed_bytes: orphan_bytes,
        removed_groups: 0,
    };
    for i in plan(&found, limit, keep) {
        let group = &found[i];
        for file in &group.files {
            match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    tracing::debug!("removing {}: {e}", file.display())
                }
                _ => {}
            }
        }
        report.removed_bytes += group.bytes;
        report.removed_groups += 1;
    }
    report
}

/// The cap in bytes, `None` for no cap.
fn limit_bytes(mib: u32) -> Option<u64> {
    (mib > 0).then(|| u64::from(mib) * 1024 * 1024)
}

impl MetadataService {
    /// Trim the art cache to its cap, when one is set and a trim is due.
    /// Runs on the periodic tick.
    pub async fn trim_art_cache_when_due(&self) {
        let Some(limit) = limit_bytes(self.settings.app().art_cache_limit) else {
            return;
        };
        {
            let mut last = LAST.lock();
            let mut trimmed = TRIMMED.lock();
            let wait = if *trimmed { EVERY } else { FIRST_AFTER };
            if last.elapsed() < wait {
                return;
            }
            *last = Instant::now();
            *trimmed = true;
        }
        let keep = IN_USE.lock().clone();
        let images = irori_core::Paths::get().images_dir();
        let result = self
            .spawn_blocking(move || trim(&images, limit, &keep))
            .await;
        match result {
            Ok(report) if report.removed_groups > 0 => tracing::info!(
                "art cache: removed {} images ({} bytes) of {} bytes",
                report.removed_groups,
                report.removed_bytes,
                report.before
            ),
            Ok(_) => {}
            Err(e) => tracing::warn!("trimming the art cache: {e:#}"),
        }
    }
}

#[cfg(test)]
mod tests;
