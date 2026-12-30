//! On-demand, event-driven `~/Downloads` watcher for free Nexus Mods accounts.
//!
//! When a free Nexus Mods user clicks Download in Irori, Irori opens the mod's
//! `?tab=files` page and registers the `nxm://` handler. If the user clicks
//! "Manual / Slow download" instead of "Mod manager download", the browser
//! saves the archive into `~/Downloads` without firing `nxm://`.
//!
//! While at least one free Nexus download is pending (up to 10 minutes), this
//! module attaches a `notify` (`inotify` on Linux) watcher to `~/Downloads`
//! and automatically imports the matching completed archive into the target
//! game. As soon as all pending downloads finish, cancel (via `nxm://`), or
//! expire, the watcher task exits and drops the OS watch completely.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use irori_core::{GameId, Notice, NoticeLevel};
use irori_core_io::fs_watch::{self, RecursiveMode};
use irori_mods::nexus::ModFile;
use irori_mods::{ModEntry, ModSource};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

use irori_services::Backend;

use crate::Svc;
use crate::mods::{InstallOutcome, new_entry};

/// Maximum time a pending free Nexus browser download is watched.
const WATCH_TTL: Duration = Duration::from_secs(10 * 60);
/// Coalesce burst filesystem events from browsers writing/renaming a download.
const EVENT_DEBOUNCE: Duration = Duration::from_millis(350);
/// Short stability check confirming the file size stopped changing.
const SETTLE_CHECK: Duration = Duration::from_millis(250);
/// Browser in-progress temporary download suffixes.
const PARTIAL_SUFFIXES: [&str; 4] = [".part", ".crdownload", ".download", ".tmp"];
/// Cap directory entries scanned per wakeup to stay fast on huge folders.
const MAX_SCAN_ENTRIES: usize = 5_000;

#[derive(Debug, Clone)]
pub(crate) struct ExpectedNexusFile {
    pub file_id: u64,
    pub file_name: String,
    pub version: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
struct PendingWatch {
    game_id: GameId,
    domain: String,
    mod_id: u64,
    mod_name: String,
    mod_version: Option<String>,
    author: Option<String>,
    summary: Option<String>,
    files: Vec<ExpectedNexusFile>,
    started_at: SystemTime,
    expires_at: Instant,
}

static PENDING: Lazy<Mutex<Vec<PendingWatch>>> = Lazy::new(|| Mutex::new(Vec::new()));
static WATCHER_RUNNING: AtomicBool = AtomicBool::new(false);

/// Cancel any active `~/Downloads` watch for `(domain, mod_id)` (e.g. when the
/// user completed the download through `nxm://` instead of Slow download).
pub(crate) fn cancel_watch(domain: &str, mod_id: u64) {
    PENDING
        .lock()
        .retain(|w| !(w.domain.eq_ignore_ascii_case(domain) && w.mod_id == mod_id));
}

/// Check if `candidate_name` matches `expected_name` directly (case-insensitive)
/// or as a browser-deduplicated copy like `archive (1).zip` when `allow_dedup`
/// is true (only enabled when we can verify the byte size).
pub(crate) fn filename_matches(
    candidate_name: &str,
    expected_name: &str,
    allow_dedup: bool,
) -> bool {
    if candidate_name.eq_ignore_ascii_case(expected_name) {
        return true;
    }
    if !allow_dedup {
        return false;
    }
    let exp_path = Path::new(expected_name);
    let cand_path = Path::new(candidate_name);
    let (Some(exp_stem), Some(exp_ext), Some(cand_stem), Some(cand_ext)) = (
        exp_path.file_stem().and_then(|s| s.to_str()),
        exp_path.extension().and_then(|s| s.to_str()),
        cand_path.file_stem().and_then(|s| s.to_str()),
        cand_path.extension().and_then(|s| s.to_str()),
    ) else {
        return false;
    };
    if !cand_ext.eq_ignore_ascii_case(exp_ext) || cand_stem.len() <= exp_stem.len() {
        return false;
    }
    let Some((prefix, rest)) = cand_stem.split_at_checked(exp_stem.len()) else {
        return false;
    };
    if !prefix.eq_ignore_ascii_case(exp_stem) {
        return false;
    }
    let rest = rest.trim();
    rest.strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn size_matches(actual: u64, expected: u64) -> bool {
    if actual == 0 {
        return false;
    }
    if expected == 0 {
        return true;
    }
    if actual == expected {
        return true;
    }
    // Nexus v1 occasionally reports only `size_kb` rounded to 1 KiB increments.
    expected.is_multiple_of(1024) && actual.abs_diff(expected) <= 1024
}

/// Scan `dir` for a completed, non-symlink regular file matching `expected`
/// modified on or after `min_modified` (when provided).
pub(crate) fn find_completed_download(
    dir: &Path,
    expected: &ExpectedNexusFile,
    min_modified: Option<SystemTime>,
) -> Option<(PathBuf, u64)> {
    let entries: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .take(MAX_SCAN_ENTRIES)
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();

    let allow_dedup = expected.size_bytes > 0;
    for (name, path) in &entries {
        let lower = name.to_ascii_lowercase();
        if PARTIAL_SUFFIXES.iter().any(|suf| lower.ends_with(suf)) {
            continue;
        }
        if !filename_matches(name, &expected.file_name, allow_dedup) {
            continue;
        }
        // Skip while a browser sibling partial file still exists for this name.
        let has_partial = entries.iter().any(|(other, _)| {
            PARTIAL_SUFFIXES
                .iter()
                .any(|suf| other.eq_ignore_ascii_case(&format!("{name}{suf}")))
        });
        if has_partial {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        if let (Some(floor), Ok(mtime)) = (min_modified, meta.modified())
            && mtime < floor
        {
            continue;
        }
        let len = meta.len();
        if size_matches(len, expected.size_bytes) {
            return Some((path.clone(), len));
        }
    }
    None
}

fn prune_expired(pending: &mut Vec<PendingWatch>, now: Instant) {
    pending.retain(|w| w.expires_at > now);
}

fn next_expiry_wait(pending: &[PendingWatch], now: Instant) -> Option<Duration> {
    pending
        .iter()
        .map(|w| w.expires_at.saturating_duration_since(now))
        .min()
}

impl Svc<'_> {
    /// Register an on-demand `~/Downloads` watch for a free Nexus Mods download
    /// whose files page was just opened in the user's browser.
    pub async fn watch_nexus_browser_download(
        &self,
        id: &GameId,
        domain: &str,
        mod_id: u64,
        fallback_name: &str,
    ) {
        let Some(download_dir) = dirs::download_dir().filter(|d| d.is_dir()) else {
            return;
        };
        let Ok((info, raw_files)) = self.nexus_mod(domain, mod_id).await else {
            return;
        };
        let files: Vec<ExpectedNexusFile> = raw_files
            .into_iter()
            .filter(ModFile::is_current)
            .filter(|f| !f.file_name.trim().is_empty())
            .map(|f| ExpectedNexusFile {
                file_id: f.file_id,
                file_name: f.file_name,
                version: f.version,
                size_bytes: f.size_bytes,
            })
            .collect();
        if files.is_empty() {
            return;
        }

        let watch = PendingWatch {
            game_id: id.clone(),
            domain: domain.to_string(),
            mod_id,
            mod_name: if info.name.trim().is_empty() {
                fallback_name.to_string()
            } else {
                info.name
            },
            mod_version: (!info.version.trim().is_empty()).then_some(info.version),
            author: (!info.author.trim().is_empty()).then_some(info.author),
            summary: (!info.summary.trim().is_empty()).then_some(info.summary),
            files,
            started_at: SystemTime::now()
                .checked_sub(Duration::from_secs(5))
                .unwrap_or(SystemTime::UNIX_EPOCH),
            expires_at: Instant::now() + WATCH_TTL,
        };

        {
            let mut pending = PENDING.lock();
            prune_expired(&mut pending, Instant::now());
            pending.retain(|w| !(w.domain.eq_ignore_ascii_case(domain) && w.mod_id == mod_id));
            pending.push(watch);
        }

        if WATCHER_RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let backend = self.0.clone();
            irori_core::task::spawn(async move {
                run_watcher(backend, download_dir).await;
            });
        }
    }
}

async fn run_watcher(backend: Backend, download_dir: PathBuf) {
    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            WATCHER_RUNNING.store(false, Ordering::Release);
        }
    }
    let _guard = ResetGuard;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let mut watcher = match fs_watch::subscribe(move |_| {
        let _ = tx.send(());
    }) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!("could not start Downloads watcher for Nexus mods: {e}");
            return;
        }
    };

    if let Err(e) = watcher.watch(&download_dir, RecursiveMode::NonRecursive) {
        tracing::warn!(
            "could not watch {} for Nexus downloads: {e}",
            download_dir.display()
        );
        return;
    }

    loop {
        let wait = {
            let mut pending = PENDING.lock();
            prune_expired(&mut pending, Instant::now());
            match next_expiry_wait(&pending, Instant::now()) {
                Some(d) => d,
                None => break,
            }
        };

        match tokio::time::timeout(wait, rx.recv()).await {
            Ok(Some(())) => {
                // Coalesce burst write/rename events before scanning once.
                tokio::time::sleep(EVENT_DEBOUNCE).await;
                while rx.try_recv().is_ok() {}
                process_matches(&backend, &download_dir).await;
            }
            Ok(None) => break,
            Err(_) => {
                // Timeout reached the earliest expiry; prune on next iteration.
            }
        }
    }
    drop(watcher);
}

async fn process_matches(backend: &Backend, download_dir: &Path) {
    let snapshot: Vec<PendingWatch> = {
        let mut pending = PENDING.lock();
        prune_expired(&mut pending, Instant::now());
        pending.clone()
    };

    for watch in snapshot {
        let found = watch.files.iter().find_map(|f| {
            find_completed_download(download_dir, f, Some(watch.started_at))
                .map(|(p, len)| (f, p, len))
        });
        let Some((matched_file, path, initial_len)) = found else {
            continue;
        };

        // Confirm the browser finished writing before touching the archive.
        tokio::time::sleep(SETTLE_CHECK).await;
        let stable = fs::symlink_metadata(&path)
            .ok()
            .is_some_and(|m| m.file_type().is_file() && m.len() == initial_len);
        if !stable {
            continue;
        }

        // Atomically claim the pending watch so no concurrent event double-imports it.
        let claimed = {
            let mut pending = PENDING.lock();
            let before = pending.len();
            pending.retain(|w| {
                !(w.domain.eq_ignore_ascii_case(&watch.domain) && w.mod_id == watch.mod_id)
            });
            pending.len() < before
        };
        if !claimed {
            continue;
        }

        // If a running Nexus Collection is waiting for this file, hand the archive
        // to it so saved FOMOD presets and addon flags apply cleanly.
        if Svc(backend).deliver_collection_archive(
            &watch.domain,
            watch.mod_id,
            matched_file.file_id,
            path.clone(),
        ) {
            continue;
        }

        let version = (!matched_file.version.trim().is_empty())
            .then(|| matched_file.version.clone())
            .or_else(|| watch.mod_version.clone());
        let mut entry: ModEntry = new_entry(
            watch.mod_name.clone(),
            version,
            ModSource::Nexus {
                domain: watch.domain.clone(),
                mod_id: watch.mod_id,
                file_id: matched_file.file_id,
            },
        );
        entry.author = watch.author.clone();
        entry.summary = watch.summary.clone();

        match Svc(backend)
            .install_from_file(&watch.game_id, &path, entry, None)
            .await
        {
            Ok(InstallOutcome::Installed { name }) => {
                backend.bus.notice(Notice::new(
                    NoticeLevel::Success,
                    format!("Imported Nexus mod from Downloads: {name}"),
                ));
            }
            Ok(InstallOutcome::Choose(_)) => {
                backend.bus.notice(Notice::new(
                    NoticeLevel::Info,
                    format!(
                        "Downloaded {}. Complete its FOMOD installer in the Mods tab.",
                        watch.mod_name
                    ),
                ));
            }
            Err(e) => {
                tracing::warn!(
                    "auto-importing Nexus download {} for {}: {e:#}",
                    path.display(),
                    watch.game_id
                );
                backend.bus.notice(
                    Notice::new(
                        NoticeLevel::Warning,
                        format!("Could not import {}", watch.mod_name),
                    )
                    .message(format!("{e:#}")),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expected(name: &str, size_bytes: u64) -> ExpectedNexusFile {
        ExpectedNexusFile {
            file_id: 42,
            file_name: name.into(),
            version: "1.0".into(),
            size_bytes,
        }
    }

    #[test]
    fn matches_exact_and_browser_deduplicated_names() {
        assert!(filename_matches(
            "MyMod-123-1-0.zip",
            "mymod-123-1-0.zip",
            false
        ));
        assert!(filename_matches(
            "MyMod-123-1-0 (1).zip",
            "MyMod-123-1-0.zip",
            true
        ));
        assert!(!filename_matches(
            "MyMod-123-1-0 (1).zip",
            "MyMod-123-1-0.zip",
            false
        ));
        assert!(!filename_matches(
            "MyMod-123-1-0-extra.zip",
            "MyMod-123-1-0.zip",
            true
        ));
    }

    #[test]
    fn ignores_partial_files_symlinks_and_size_mismatches() {
        let dir = tempfile::tempdir().unwrap();
        let target = expected("UltrawideFix.7z", 12);

        // Partial download still in progress alongside target name: rejected.
        fs::write(dir.path().join("UltrawideFix.7z"), b"0123456789ab").unwrap();
        fs::write(dir.path().join("UltrawideFix.7z.crdownload"), b"tmp").unwrap();
        assert!(find_completed_download(dir.path(), &target, None).is_none());

        // Remove partial sibling: now accepted with exact size.
        fs::remove_file(dir.path().join("UltrawideFix.7z.crdownload")).unwrap();
        let (found, len) = find_completed_download(dir.path(), &target, None).unwrap();
        assert_eq!(found, dir.path().join("UltrawideFix.7z"));
        assert_eq!(len, 12);

        // Wrong byte size: rejected.
        let wrong_size = expected("UltrawideFix.7z", 999);
        assert!(find_completed_download(dir.path(), &wrong_size, None).is_none());

        // Stale file older than min_modified floor: rejected.
        let future_floor = SystemTime::now() + Duration::from_secs(60);
        assert!(find_completed_download(dir.path(), &target, Some(future_floor)).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn ignores_symlinks_in_downloads_folder() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.zip");
        fs::write(&real, b"hello").unwrap();
        std::os::unix::fs::symlink(&real, dir.path().join("LinkedMod.zip")).unwrap();

        let target = expected("LinkedMod.zip", 5);
        assert!(find_completed_download(dir.path(), &target, None).is_none());
    }
}
