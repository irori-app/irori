//! Blocking half of the watcher. Owns only the current session's parsed
//! results, targets, and registrations. Never reads an installation on a tick.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::discover::{Target, TargetKind};
use irori_core::AchievementSignal;
use irori_core_io::fs_watch::WatchHub;

mod paths;
pub use self::paths::Batch;
use self::paths::Watches;
use crate::catalogue::FileSession;

const MAX_RETRIES: u8 = 3;

pub enum Read {
    Confirm,
    Rebind,
    Language(String),
    Changes(Batch),
    Uncovered,
    Retry,
}

pub struct Session {
    pub local: Option<FileSession>,
    watch: Watches,
    pub claimed: bool,
    store_targets: Vec<Target>,
    retries: HashMap<PathBuf, u8>,
}

impl Session {
    pub fn open(local: Option<FileSession>, signal: AchievementSignal, claimed: bool) -> Self {
        // Legacy store signals have no type tag. ReXGlue supplies directories
        // named "achievements". Steam and console stores supply files. The
        // emulator discovery API is typed even for extensionless .1911 saves.
        let store_targets = match signal {
            AchievementSignal::Files(paths) => paths
                .into_iter()
                .map(|path| {
                    let kind = if path.is_dir()
                        || path.file_name().is_some_and(|n| {
                            n.eq_ignore_ascii_case(std::ffi::OsStr::new("achievements"))
                        }) {
                        TargetKind::Directory
                    } else {
                        TargetKind::File
                    };
                    Target { path, kind }
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut session = Self {
            local,
            watch: Watches::new(WatchHub::global().clone()),
            store_targets,
            claimed,
            retries: HashMap::new(),
        };
        session.watch.arm(session.targets(), false);
        session
    }

    fn targets(&self) -> Vec<Target> {
        let mut targets = self
            .local
            .as_ref()
            .map(|f| f.targets().to_vec())
            .unwrap_or_default();
        if !self.claimed {
            targets.extend_from_slice(&self.store_targets);
        }
        targets
    }

    pub async fn changed(&self) {
        self.watch.changes.wake.notified().await;
    }

    pub fn take_changes(&self) -> Read {
        Read::Changes(self.watch.changes.take())
    }

    pub fn targets_armed(&self) -> &[Target] {
        &self.watch.targets
    }

    pub fn has_retry(&self) -> bool {
        !self.retries.is_empty()
    }

    pub fn partial(&self) -> bool {
        // Truncated discovery has no missing path to re-register. Reconcile
        // it at exit instead of scheduling a permanent empty poll.
        !self.watch.uncovered.is_empty()
    }

    fn changed_paths(&mut self, read: Read) -> HashSet<PathBuf> {
        match read {
            Read::Rebind => {
                self.watch.arm(self.targets(), false);
                HashSet::new()
            }
            Read::Confirm => self
                .local
                .iter()
                .flat_map(|files| files.targets())
                .map(|t| t.path.clone())
                .collect(),
            Read::Changes(batch) => {
                if batch.rescan || batch.rearm {
                    self.watch.arm(self.targets(), batch.rescan);
                }
                if batch.rescan {
                    self.watch.targets.iter().map(|t| t.path.clone()).collect()
                } else {
                    batch.paths
                }
            }
            Read::Uncovered => {
                let paths = self
                    .watch
                    .uncovered
                    .iter()
                    .map(|t| t.path.clone())
                    .collect();
                self.watch.recover();
                paths
            }
            Read::Retry => self.retries.keys().cloned().collect(),
            Read::Language(language) => {
                if let Some(files) = &mut self.local {
                    files.set_language(&language);
                }
                HashSet::new()
            }
        }
    }

    /// Changes while the worker reads stay in a fresh pending set. A new
    /// target (e.g. a new profile) gets a confirmation after registration
    /// so a write in the discovery/registration gap is observed as well.
    pub fn read(&mut self, read: Read) -> (bool, bool) {
        let confirm = matches!(read, Read::Confirm);
        let retry = matches!(read, Read::Retry);
        let language = matches!(read, Read::Language(_));
        let mut changed = self.changed_paths(read);
        let store = self.store_targets.iter().any(|t| changed.contains(&t.path));
        let Some(files) = self.local.as_mut() else {
            return (false, store);
        };
        let paths: Vec<_> = files
            .targets()
            .iter()
            .filter(|t| changed.contains(&t.path))
            .map(|t| t.path.clone())
            .collect();
        if paths.is_empty() {
            return (language, store);
        }
        let mut failed = if confirm {
            files.confirm(&paths)
        } else {
            files.refresh(&paths)
        };
        let targets = self.targets();
        if targets != self.watch.targets {
            let previous: HashSet<_> = self.watch.targets.iter().collect();
            let added: Vec<_> = targets
                .iter()
                .filter(|t| !previous.contains(t))
                .map(|t| t.path.clone())
                .collect();
            self.watch.arm(targets, false);
            if !added.is_empty()
                && let Some(files) = &mut self.local
            {
                for path in files.confirm(&added) {
                    if !failed.contains(&path) {
                        failed.push(path);
                    }
                }
                changed.extend(added);
            }
        }
        // The discovery API reports all still-unavailable files. A change
        // to B must not restart an exhausted retry budget for A.
        let exhausted = self.update_retries(&changed, failed, retry);
        if !exhausted.is_empty()
            && let Some(files) = &mut self.local
            && files.expire_retries(&exhausted)
        {
            let targets = self.targets();
            if targets != self.watch.targets {
                self.watch.arm(targets, false);
            }
        }
        (true, store)
    }

    fn update_retries(
        &mut self,
        paths: &HashSet<PathBuf>,
        failed: Vec<PathBuf>,
        retry: bool,
    ) -> Vec<PathBuf> {
        self.retries.retain(|p, _| failed.contains(p));
        let mut exhausted = Vec::new();
        for path in failed {
            if !paths.contains(&path) {
                continue;
            }
            if retry {
                let count = self.retries.entry(path.clone()).or_default();
                *count += 1;
                if *count >= MAX_RETRIES {
                    self.retries.remove(&path);
                    exhausted.push(path);
                }
            } else {
                self.retries.insert(path, 0);
            }
        }
        exhausted
    }
}
