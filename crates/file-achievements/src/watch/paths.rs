//! One non-recursive subscription per session. A single queued wakeup covers
//! any number of writes. The pending set is bounded by the discovery targets.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use crate::discover::{Target, TargetKind};
use irori_core_io::fs_watch::{
    Event, EventKind, RecursiveMode, WatchGuard, WatchHub, notify::event::CreateKind,
    notify::event::ModifyKind, notify::event::RemoveKind,
};
use parking_lot::{Mutex, RwLock};
use tokio::sync::Notify;

const MAX_DEPTH: usize = 8;
const MAX_DIRECTORIES: usize = 128;

#[derive(Default, Debug)]
pub struct Batch {
    pub paths: HashSet<PathBuf>,
    pub rearm: bool,
    pub rescan: bool,
}

#[derive(Default)]
pub(super) struct Changes {
    pending: Mutex<Batch>,
    pub(super) wake: Notify,
}

impl Changes {
    fn receive(&self, event: &Event, rules: &Rules) {
        if event.kind.is_access() {
            return;
        }
        let mut batch = self.pending.lock();
        let empty = batch.paths.is_empty() && !batch.rescan;
        if event.need_rescan() {
            batch.rescan = true;
        } else {
            for path in &event.paths {
                // Losing a watched directory invalidates its OS registration.
                if rules.contains_key(path)
                    && (event.kind.is_remove()
                        || matches!(event.kind, EventKind::Modify(ModifyKind::Name(_))))
                {
                    batch.rescan = true;
                }
                let Some(parent) = path.parent() else {
                    continue;
                };
                let Some(rules) = rules.get(parent) else {
                    continue;
                };
                for rule in rules {
                    // A typed directory is a profile root, except for
                    // ReXGlue's directory of achievement TOMLs.
                    if rule.name.is_none()
                        && !matches!(
                            event.kind,
                            EventKind::Create(CreateKind::Folder | CreateKind::Any)
                                | EventKind::Remove(RemoveKind::Folder | RemoveKind::Any)
                                | EventKind::Modify(ModifyKind::Name(_))
                                | EventKind::Any
                        )
                        && !path.extension().is_some_and(|ext| {
                            ext.eq_ignore_ascii_case(std::ffi::OsStr::new("toml"))
                        })
                    {
                        continue;
                    }
                    if rule.name.as_ref().is_none_or(|expected| {
                        path.file_name()
                            .is_some_and(|n| n.eq_ignore_ascii_case(expected))
                    }) {
                        batch.paths.insert(rule.target.clone());
                        batch.rearm |= rule.pending;
                    }
                }
            }
        }
        if empty && (batch.rescan || !batch.paths.is_empty()) {
            self.wake.notify_one();
        }
    }

    pub(super) fn take(&self) -> Batch {
        std::mem::take(&mut *self.pending.lock())
    }
}

#[derive(Clone)]
struct Rule {
    target: PathBuf,
    name: Option<OsString>,
    pending: bool,
}

type Rules = HashMap<PathBuf, Vec<Rule>>;

pub(super) struct Watches {
    hub: Arc<WatchHub>,
    guard: Option<WatchGuard>,
    rules: Arc<RwLock<Rules>>,
    pub(super) changes: Arc<Changes>,
    pub(super) uncovered: Vec<Target>,
    pub(super) targets: Vec<Target>,
}

impl Watches {
    pub(super) fn new(hub: Arc<WatchHub>) -> Self {
        Self {
            hub,
            guard: None,
            rules: Arc::default(),
            changes: Arc::default(),
            uncovered: Vec::new(),
            targets: Vec::new(),
        }
    }

    /// Rebuild on a topology change, leaving old registrations alive until
    /// the new set is watching. After a backend error explicitly release
    /// stale registrations first, then reconcile every target.
    pub(super) fn arm(&mut self, targets: Vec<Target>, lost: bool) {
        let old = self.guard.take();
        let old = (!lost).then_some(old);
        self.rules = Arc::default();
        self.uncovered.clone_from(&targets);
        self.targets = targets;
        self.recover();
        drop(old);
    }

    /// Retry only targets which failed to attach. Never lock the rule table
    /// across an OS watch call (the notify thread needs it to dispatch).
    pub(super) fn recover(&mut self) {
        if self.uncovered.is_empty() {
            return;
        }
        if self.guard.is_none() {
            let changes = Arc::clone(&self.changes);
            let rules = Arc::clone(&self.rules);
            match self
                .hub
                .subscribe(move |ev| changes.receive(ev, &rules.read()))
            {
                Ok(guard) => self.guard = Some(guard),
                Err(e) => {
                    tracing::debug!("achievement watch unavailable: {e}");
                    return;
                }
            }
        }
        let Some(guard) = self.guard.as_mut() else {
            return;
        };
        let mut failed = HashSet::new();
        self.uncovered.retain(|target| {
            let Some((dir, rule)) = anchor(target) else {
                return true;
            };
            if failed.contains(&dir) {
                return true;
            }
            let already_watching = self.rules.read().contains_key(&dir);
            if !already_watching {
                if self.rules.read().len() >= MAX_DIRECTORIES {
                    return true;
                }
                if let Err(e) = guard.watch(&dir, RecursiveMode::NonRecursive) {
                    tracing::debug!("watching {}: {e}", dir.display());
                    failed.insert(dir);
                    return true;
                }
            }
            self.rules
                .write()
                .entry(dir.clone())
                .or_default()
                .push(rule.clone());
            // Creation during watch setup has no guaranteed event. Re-arm if
            // the missing segment appeared before the filter was installed.
            if rule.pending
                && let Some(name) = rule.name
                && dir.join(name).is_dir()
            {
                let mut batch = self.changes.pending.lock();
                batch.paths.insert(target.path.clone());
                batch.rearm = true;
                self.changes.wake.notify_one();
            }
            false
        });
    }
}

/// Discovery already resolved case variants. Reuse that spelling and
/// climb only on confirmed absence. A file where a directory should be
/// (or a permission error) is a failed target, not a pending segment.
fn anchor(target: &Target) -> Option<(PathBuf, Rule)> {
    let mut rule = Rule {
        target: target.path.clone(),
        name: None,
        pending: false,
    };
    let mut dir = match target.kind {
        TargetKind::File => {
            rule.name = Some(target.path.file_name()?.to_owned());
            target.path.parent()?
        }
        TargetKind::Directory => &target.path,
    };
    for _ in 0..=MAX_DEPTH {
        dir.parent()?;
        match dir.metadata() {
            Ok(meta) if meta.is_dir() => {
                #[cfg(unix)]
                let resolved = std::fs::canonicalize(dir).ok()?;
                #[cfg(not(unix))]
                let resolved = dir.to_owned();
                resolved.parent()?;
                return Some((resolved, rule));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                rule.name = Some(dir.file_name()?.to_owned());
                rule.pending = true;
                dir = dir.parent()?;
            }
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core_io::fs_watch::{
        notify::event::AccessKind, notify::event::Flag, notify::event::RenameMode,
    };

    #[test]
    fn one_wakeup_keeps_all_matching_targets_and_another_batch_during_refresh() {
        let changes = Changes::default();
        let mut rules = Rules::new();
        for name in ["achievement", "other"] {
            rules.entry("game".into()).or_default().push(Rule {
                target: PathBuf::from("game").join(name),
                name: Some(name.into()),
                pending: false,
            });
        }
        changes.receive(
            &Event::new(EventKind::Access(AccessKind::Read)).add_path("game/achievement".into()),
            &rules,
        );
        changes.receive(
            &Event::new(EventKind::Any)
                .add_path("assets/achievement".into())
                .add_path("game/unrelated".into()),
            &rules,
        );
        assert!(changes.take().paths.is_empty());
        let rename = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path("game/tmp".into())
            .add_path("game/Achievement".into());
        for _ in 0..20 {
            changes.receive(&rename, &rules);
        }
        changes.receive(
            &Event::new(EventKind::Any).add_path("game/other".into()),
            &rules,
        );
        assert_eq!(
            changes.take().paths,
            HashSet::from(["game/achievement".into(), "game/other".into()])
        );
        changes.receive(&rename, &rules);
        assert_eq!(
            changes.take().paths,
            HashSet::from(["game/achievement".into()])
        );
        changes.receive(&Event::new(EventKind::Other).set_flag(Flag::Rescan), &rules);
        assert!(changes.take().rescan);
        assert!(!changes.take().rescan);
    }

    #[test]
    fn five_directories_retry_only_the_uncovered_target_and_release_guards() {
        let tmp = tempfile::tempdir().unwrap();
        let hub = WatchHub::new();
        let mut targets = Vec::new();
        let broken = tmp.path().join("4");
        for n in 0..5 {
            let parent = tmp.path().join(n.to_string());
            if n == 4 {
                std::fs::write(&parent, "blocked").unwrap();
            } else {
                std::fs::create_dir(&parent).unwrap();
            }
            targets.push(Target {
                path: parent.join("achievement"),
                kind: TargetKind::File,
            });
        }
        let mut watches = Watches::new(hub.clone());
        watches.arm(targets.clone(), false);
        assert_eq!(watches.uncovered, targets[4..]);
        assert_eq!(watches.rules.read().len(), 4);
        std::fs::remove_file(&broken).unwrap();
        std::fs::create_dir(&broken).unwrap();
        watches.recover();
        assert!(watches.uncovered.is_empty());
        assert_eq!(watches.rules.read().len(), 5);
        assert!(watches.rules.read().values().all(|r| r.len() == 1));
        drop(watches);
        for _ in 0..20 {
            let mut watches = Watches::new(hub.clone());
            watches.arm(targets.clone(), false);
            let weak = Arc::downgrade(&watches.changes);
            drop(watches);
            assert!(weak.upgrade().is_none());
            assert_eq!(Arc::strong_count(&hub), 1);
        }
    }
}
