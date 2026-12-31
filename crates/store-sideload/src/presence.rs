//! Bounded, deduplicated presence checks for sideloaded apps with hung-mount
//! backoff so a stalled network drive neither blocks healthy apps nor leaks
//! blocking worker threads on repeat rechecks.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use irori_core::{GameInfo, InstallPlatform};
use parking_lot::Mutex;
use tokio::sync::Semaphore;

use crate::AVAILABILITY_TIMEOUT;
use crate::app::{AppExtras, SideloadPlatform, StoredApp};
use crate::flatpak;

/// Maximum directory batches probed concurrently so a hung mount occupies at
/// most one slot while healthy directories finish on the remaining slots.
const MAX_CONCURRENT_CHECKS: usize = 8;

/// How long a timed-out directory is skipped on background rechecks before
/// being probed again. Cleared immediately on explicit `Store::refresh()`.
pub(crate) const HUNG_DIR_BACKOFF: Duration = Duration::from_secs(30);

/// Tracks parent directories whose presence probes recently timed out.
#[derive(Default)]
pub(crate) struct TimedOutDirs {
    entries: Mutex<HashMap<PathBuf, Instant>>,
}

impl TimedOutDirs {
    /// Returns `true` when `path` or any ancestor directory timed out within
    /// `backoff`, pruning expired entries along the way.
    pub(crate) fn is_backed_off(&self, path: &Path, now: Instant, backoff: Duration) -> bool {
        let mut guard = self.entries.lock();
        guard.retain(|_, &mut since| now.saturating_duration_since(since) < backoff);
        if guard.is_empty() {
            return false;
        }
        path.ancestors().any(|anc| guard.contains_key(anc))
    }

    pub(crate) fn record_timeout(&self, dir: PathBuf, now: Instant) {
        self.entries.lock().insert(dir, now);
    }

    pub(crate) fn clear(&self) {
        self.entries.lock().clear();
    }
}

/// `dir`, or its nearest ancestor that exists (a drive's mount point).
pub(crate) fn nearest_existing(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.is_dir())
        .map(Path::to_path_buf)
}

pub(crate) fn bitset_contains(bits: &[u64], idx: usize) -> bool {
    bits.get(idx / 64)
        .is_some_and(|word| (word & (1u64 << (idx % 64))) != 0)
}

pub(crate) fn bitset_set(bits: &mut [u64], idx: usize) {
    if let Some(word) = bits.get_mut(idx / 64) {
        *word |= 1u64 << (idx % 64);
    }
}

/// Deduplicated parent directories of all path-checked non-browser apps,
/// avoiding per-game `app_name` clones before resolving watch roots.
pub(crate) fn presence_parent_dirs(
    games: &[Arc<GameInfo>],
    explicit_install_folders: &[u64],
    extras_map: &HashMap<usize, Box<AppExtras>>,
) -> BTreeSet<PathBuf> {
    let mut parents = BTreeSet::new();
    for (idx, g) in games.iter().enumerate() {
        let install = g.install.as_ref();
        let platform = install
            .map(|i| i.platform)
            .or_else(|| g.platforms.first().copied());
        if platform == Some(InstallPlatform::Browser)
            || g.flatpak_app_id.is_some()
            || g.ms_store_aumid.is_some()
            || g.desktop_entry_id.is_some()
        {
            continue;
        }
        let extras = extras_map.get(&idx).map(Box::as_ref);
        let explicit = bitset_contains(explicit_install_folders, idx);
        let install_folder = extras
            .and_then(|e| e.install_folder.as_deref())
            .or_else(|| {
                explicit.then(|| {
                    install
                        .map(|i| i.install_path.as_str())
                        .filter(|s| !s.is_empty())
                        .map(Path::new)
                })?
            });
        let exe = install
            .map(|i| i.executable.as_str())
            .filter(|s| !s.is_empty())
            .map(Path::new);
        let path = if extras.is_some_and(|e| e.launch_link.is_some()) {
            install_folder
        } else if extras.is_some_and(|e| e.command.is_some()) {
            exe.or(install_folder)
        } else {
            exe
        };
        if let Some(parent) = path.and_then(Path::parent) {
            parents.insert(parent.to_path_buf());
        }
    }
    parents
}

/// Apps (other than web apps) whose program is not there, or did not answer
/// in time. Deduplicates identical paths by index so large libraries sharing
/// executables allocate zero per-app `String`/`PathBuf` clones for present apps.
pub(crate) async fn missing_programs(
    apps: &[StoredApp],
    timed_out: &TimedOutDirs,
) -> HashSet<String> {
    let mut missing = HashSet::new();
    let mut by_path: HashMap<&Path, Vec<usize>> = HashMap::new();
    let mut flatpaks: Vec<(String, String)> = Vec::new();
    let mut desktop_entries: Vec<crate::desktop_entry::DesktopPresenceEntry> = Vec::new();
    let now = Instant::now();

    for (idx, s) in apps.iter().enumerate() {
        if s.app.platform == SideloadPlatform::Browser || s.app.ms_store_aumid.is_some() {
            continue;
        }
        if s.app.desktop_entry_id.is_some() {
            desktop_entries.push(crate::desktop_entry::DesktopPresenceEntry {
                app_name: s.app_name.clone(),
                try_exec: s.app.try_exec.clone(),
                program: crate::desktop_entry::presence_program_of(
                    s.app.command.as_deref(),
                    s.app
                        .executable
                        .as_deref()
                        .map(|p| p.to_string_lossy())
                        .as_deref(),
                ),
            });
            continue;
        }
        if let Some(flatpak_id) = &s.app.flatpak_id {
            flatpaks.push((s.app_name.clone(), flatpak_id.clone()));
            continue;
        }
        let path = s.app.presence_path();
        if s.app.command.is_some() && path.is_none() {
            continue;
        }
        match path {
            None => {
                missing.insert(s.app_name.clone());
            }
            Some(p) if timed_out.is_backed_off(p, now, HUNG_DIR_BACKOFF) => {
                missing.insert(s.app_name.clone());
            }
            Some(p) => {
                by_path.entry(p).or_default().push(idx);
            }
        }
    }

    if !by_path.is_empty() {
        let mut by_dir: BTreeMap<PathBuf, Vec<(PathBuf, Vec<usize>)>> = BTreeMap::new();
        for (path, indices) in by_path {
            let dir = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| path.to_path_buf());
            by_dir
                .entry(dir)
                .or_default()
                .push((path.to_path_buf(), indices));
        }

        let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_CHECKS));
        let mut checks = tokio::task::JoinSet::new();
        for (dir, group) in by_dir {
            let sem = Arc::clone(&sem);
            checks.spawn(async move {
                let Ok(_permit) = sem.acquire_owned().await else {
                    let all: Vec<usize> = group.into_iter().flat_map(|(_, ids)| ids).collect();
                    return (dir, false, all);
                };
                let paths: Vec<PathBuf> = group.iter().map(|(p, _)| p.clone()).collect();
                match tokio::time::timeout(AVAILABILITY_TIMEOUT, probe_dir_batch(paths)).await {
                    Ok(results) => {
                        let mut group_missing = Vec::new();
                        for ((_, ids), present) in group.into_iter().zip(results) {
                            if !present {
                                group_missing.extend(ids);
                            }
                        }
                        (dir, false, group_missing)
                    }
                    Err(_) => {
                        let all: Vec<usize> = group.into_iter().flat_map(|(_, ids)| ids).collect();
                        (dir, true, all)
                    }
                }
            });
        }
        while let Some(result) = checks.join_next().await {
            if let Ok((dir, did_timeout, ids)) = result {
                if did_timeout {
                    timed_out.record_timeout(dir, Instant::now());
                }
                for idx in ids {
                    if let Some(app) = apps.get(idx) {
                        missing.insert(app.app_name.clone());
                    }
                }
            }
        }
    }

    if !flatpaks.is_empty() {
        missing.extend(flatpak::missing_flatpaks(&flatpaks).await);
    }
    if !desktop_entries.is_empty() {
        missing.extend(crate::desktop_entry::missing_desktop_apps(&desktop_entries).await);
    }
    missing
}

/// Check `(app_name, presence_path)` entries, deduplicating identical paths
/// and batching paths that share a parent directory under bounded concurrency.
pub(crate) async fn missing_paths(
    entries: Vec<(String, Option<PathBuf>)>,
    timed_out: &TimedOutDirs,
) -> HashSet<String> {
    missing_paths_with(
        entries,
        timed_out,
        AVAILABILITY_TIMEOUT,
        HUNG_DIR_BACKOFF,
        probe_dir_batch,
    )
    .await
}

async fn probe_dir_batch(paths: Vec<PathBuf>) -> Vec<bool> {
    irori_core::task::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|p| p.try_exists().unwrap_or(false))
            .collect()
    })
    .await
    .unwrap_or_default()
}

pub(crate) async fn missing_paths_with<F, Fut>(
    entries: Vec<(String, Option<PathBuf>)>,
    timed_out: &TimedOutDirs,
    timeout: Duration,
    backoff: Duration,
    probe: F,
) -> HashSet<String>
where
    F: Fn(Vec<PathBuf>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Vec<bool>> + Send + 'static,
{
    let mut missing = HashSet::new();
    let mut by_path: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let now = Instant::now();

    for (name, path) in entries {
        match path {
            None => {
                missing.insert(name);
            }
            Some(p) if timed_out.is_backed_off(&p, now, backoff) => {
                missing.insert(name);
            }
            Some(p) => {
                by_path.entry(p).or_default().push(name);
            }
        }
    }

    if by_path.is_empty() {
        return missing;
    }

    let mut by_dir: BTreeMap<PathBuf, Vec<(PathBuf, Vec<String>)>> = BTreeMap::new();
    for (path, names) in by_path {
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.clone());
        by_dir.entry(dir).or_default().push((path, names));
    }

    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_CHECKS));
    let probe = Arc::new(probe);
    let mut checks = tokio::task::JoinSet::new();

    for (dir, group) in by_dir {
        let sem = Arc::clone(&sem);
        let probe = Arc::clone(&probe);
        checks.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                let all: Vec<String> = group.into_iter().flat_map(|(_, ns)| ns).collect();
                return (dir, false, all);
            };
            let paths: Vec<PathBuf> = group.iter().map(|(p, _)| p.clone()).collect();
            match tokio::time::timeout(timeout, probe(paths)).await {
                Ok(results) => {
                    let mut group_missing = Vec::new();
                    for ((_, names), present) in group.into_iter().zip(results) {
                        if !present {
                            group_missing.extend(names);
                        }
                    }
                    (dir, false, group_missing)
                }
                Err(_) => {
                    let all: Vec<String> = group.into_iter().flat_map(|(_, ns)| ns).collect();
                    (dir, true, all)
                }
            }
        });
    }

    while let Some(result) = checks.join_next().await {
        if let Ok((dir, did_timeout, names)) = result {
            if did_timeout {
                timed_out.record_timeout(dir, Instant::now());
            }
            missing.extend(names);
        }
    }

    missing
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[tokio::test]
    async fn deduplicates_identical_paths_and_batches_same_directory() {
        let timed_out = TimedOutDirs::default();
        let batch_calls = Arc::new(AtomicUsize::new(0));
        let probed_paths = Arc::new(AtomicUsize::new(0));

        // 10 apps sharing the same path + 4 more distinct files in the same dir.
        let mut entries = Vec::new();
        let shared = PathBuf::from("/games/shared/game.sh");
        for i in 0..10 {
            entries.push((format!("shared-{i}"), Some(shared.clone())));
        }
        for i in 0..4 {
            entries.push((
                format!("sibling-{i}"),
                Some(PathBuf::from(format!("/games/shared/extra-{i}.sh"))),
            ));
        }
        entries.push(("missing-none".into(), None));

        let calls_ref = Arc::clone(&batch_calls);
        let paths_ref = Arc::clone(&probed_paths);
        let missing = missing_paths_with(
            entries,
            &timed_out,
            Duration::from_millis(200),
            Duration::from_secs(30),
            move |paths| {
                let calls_ref = Arc::clone(&calls_ref);
                let paths_ref = Arc::clone(&paths_ref);
                async move {
                    calls_ref.fetch_add(1, Ordering::SeqCst);
                    paths_ref.fetch_add(paths.len(), Ordering::SeqCst);
                    paths
                        .iter()
                        .map(|p| !p.to_string_lossy().contains("extra-3"))
                        .collect()
                }
            },
        )
        .await;

        assert_eq!(batch_calls.load(Ordering::SeqCst), 1);
        assert_eq!(probed_paths.load(Ordering::SeqCst), 5);
        assert_eq!(missing.len(), 2);
        assert!(missing.contains("missing-none"));
        assert!(missing.contains("sibling-3"));
    }

    #[tokio::test]
    async fn isolates_hung_directory_and_backs_off_repeat_rechecks() {
        let timed_out = TimedOutDirs::default();
        let hung_probes = Arc::new(AtomicUsize::new(0));
        let fast_probes = Arc::new(AtomicUsize::new(0));

        let make_entries = || {
            vec![
                ("hung-1".into(), Some(PathBuf::from("/mnt/dead-nfs/a.exe"))),
                ("hung-2".into(), Some(PathBuf::from("/mnt/dead-nfs/b.exe"))),
                ("fast-1".into(), Some(PathBuf::from("/local/dir1/ok.exe"))),
                ("fast-2".into(), Some(PathBuf::from("/local/dir2/ok.exe"))),
                ("fast-3".into(), Some(PathBuf::from("/local/dir3/ok.exe"))),
            ]
        };

        let timeout = Duration::from_millis(40);
        let backoff = Duration::from_secs(30);

        let make_probe = |hung_probes: Arc<AtomicUsize>, fast_probes: Arc<AtomicUsize>| {
            move |paths: Vec<PathBuf>| {
                let hung_probes = Arc::clone(&hung_probes);
                let fast_probes = Arc::clone(&fast_probes);
                async move {
                    if paths
                        .first()
                        .is_some_and(|p| p.starts_with("/mnt/dead-nfs"))
                    {
                        hung_probes.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(400)).await;
                        vec![true; paths.len()]
                    } else {
                        fast_probes.fetch_add(1, Ordering::SeqCst);
                        vec![true; paths.len()]
                    }
                }
            }
        };

        // First pass: hung mount times out while all healthy dirs succeed.
        let started = Instant::now();
        let missing = missing_paths_with(
            make_entries(),
            &timed_out,
            timeout,
            backoff,
            make_probe(Arc::clone(&hung_probes), Arc::clone(&fast_probes)),
        )
        .await;
        let first_elapsed = started.elapsed();

        assert!(missing.contains("hung-1"));
        assert!(missing.contains("hung-2"));
        assert!(!missing.contains("fast-1"));
        assert!(!missing.contains("fast-2"));
        assert!(!missing.contains("fast-3"));
        assert_eq!(hung_probes.load(Ordering::SeqCst), 1);
        assert_eq!(fast_probes.load(Ordering::SeqCst), 3);
        assert!(
            first_elapsed < Duration::from_millis(250),
            "hung mount should not block beyond single timeout, took {first_elapsed:?}"
        );

        // Repeat pass within backoff window: skips hung dir with zero probes.
        let started = Instant::now();
        let missing_again = missing_paths_with(
            make_entries(),
            &timed_out,
            timeout,
            backoff,
            make_probe(Arc::clone(&hung_probes), Arc::clone(&fast_probes)),
        )
        .await;
        let second_elapsed = started.elapsed();

        assert_eq!(missing_again, missing);
        assert_eq!(
            hung_probes.load(Ordering::SeqCst),
            1,
            "hung dir must be skipped while backed off"
        );
        assert_eq!(fast_probes.load(Ordering::SeqCst), 6);
        assert!(
            second_elapsed < Duration::from_millis(30),
            "backed-off repeat check should finish immediately, took {second_elapsed:?}"
        );

        // Clearing backoff (explicit refresh) re-probes the previously hung dir.
        timed_out.clear();
        let recovered = missing_paths_with(
            make_entries(),
            &timed_out,
            Duration::from_millis(500),
            backoff,
            make_probe(Arc::clone(&hung_probes), Arc::clone(&fast_probes)),
        )
        .await;
        assert!(recovered.is_empty());
        assert_eq!(hung_probes.load(Ordering::SeqCst), 2);
    }
}
