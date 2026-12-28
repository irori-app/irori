//! Keep the subscription live during games. The last edit and a revision
//! replace an unbounded event queue. A new edit during a scan remains pending.
use crate::{EmulationStore, exo};
use irori_core::activity::Activity;
use std::{
    path::PathBuf,
    sync::{Weak, atomic::Ordering},
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{Instant, sleep_until},
};

#[derive(Default)]
pub(super) struct Changes {
    pub(super) revision: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    pub(super) auto_scans: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    pub(super) late_events: parking_lot::Mutex<Vec<(irori_core::fs_watch::EventKind, bool)>>,
}

const SETTLE: Duration = Duration::from_secs(2);

// ReadDirectoryChangesW can report a delayed FILE_ACTION_MODIFIED for
// the directory after reporting a child write. Only fold a hint for the
// exact parent we already know. No stat calls on the shared watcher thread.
// An add, delete or rename of that directory invalidates the remembered
// path. An overflow or ambiguous batch always requests a scan.
#[cfg(any(windows, test))]
fn windows_directory_echo(
    parent: &mut Option<PathBuf>,
    event: &irori_core::fs_watch::Event,
) -> bool {
    use irori_core::fs_watch::{EventKind, notify::event::ModifyKind};

    let [path] = event.paths.as_slice() else {
        *parent = None;
        return false;
    };
    if event.need_rescan() {
        *parent = None;
        return false;
    }
    if event.kind == EventKind::Modify(ModifyKind::Any) && parent.as_ref() == Some(path) {
        return true;
    }
    if parent.as_deref() != path.parent() {
        *parent = path.parent().map(PathBuf::from);
    }
    false
}

impl EmulationStore {
    /// Watch the ROM folders and rescan after changes settle. Re-armed when
    /// the folders change.
    pub(super) fn watch(&self) {
        use irori_core::fs_watch::{self, RecursiveMode};
        let folders = self.folders();
        let mut slot = self.watcher.lock();
        if slot.as_ref().is_some_and(|(f, _)| *f == folders) {
            return;
        }
        *slot = None;
        if folders.is_empty() {
            return;
        }
        let Some(runtime) = self.runtime.lock().clone() else {
            return;
        };
        let change = self.changes.clone();
        let (tx, rx) = watch::channel(Instant::now());
        #[cfg(windows)]
        let last_parent = parking_lot::Mutex::new(None);
        let mut watcher = match fs_watch::subscribe(move |event| {
            #[cfg(windows)]
            if windows_directory_echo(&mut last_parent.lock(), event) {
                return;
            }
            if !event.kind.is_access() {
                #[cfg(test)]
                if change.auto_scans.load(Ordering::Relaxed) != 0 {
                    // Distinguish a new filesystem hint from replaying a
                    // consumed revision. Never include user paths.
                    let mut late = change.late_events.lock();
                    if late.len() < 8 {
                        late.push((
                            event.kind,
                            event.paths.iter().any(|p| p.extension().is_some()),
                        ));
                    }
                }
                change.revision.fetch_add(1, Ordering::Release);
                tx.send_replace(Instant::now());
            }
        }) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("watching ROM folders: {e}");
                return;
            }
        };
        for folder in &folders {
            if exo::contains_exo_roots(folder) {
                for dir in exo::watch_dirs(folder) {
                    if let Err(e) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
                        tracing::warn!("watching {}: {e}", dir.display());
                    }
                }
            } else if let Err(e) = watcher.watch(folder, RecursiveMode::Recursive) {
                tracing::warn!("watching {}: {e}", folder.display());
            }
        }
        runtime.spawn(watch_folders(
            self.me.clone(),
            folders.clone(),
            rx,
            self.activity.get().cloned(),
        ));
        *slot = Some((folders, watcher));
    }
}

async fn watch_folders(
    me: Weak<EmulationStore>,
    roots: Vec<PathBuf>,
    mut rx: watch::Receiver<Instant>,
    activity: Option<Activity>,
) {
    while rx.changed().await.is_ok() {
        loop {
            // No permit, store reference or file handle is held here.
            if let Some(a) = &activity {
                a.wait_maintenance().await;
            }
            let due = *rx.borrow_and_update() + SETTLE;
            if due > Instant::now() {
                sleep_until(due).await;
            }
            let Some(store) = me.upgrade() else { return };
            let mut complete = store.scan_lock.lock().await;
            let revision = store.changes.revision.load(Ordering::Acquire);
            match rx.has_changed() {
                Err(_) => return,
                Ok(true) => continue,
                Ok(false) => {}
            }
            if *complete == revision {
                break;
            }
            if store.folders() != roots {
                store.watch();
                return;
            }
            if activity.as_ref().is_some_and(|a| !a.maintenance_ready()) {
                continue;
            }
            irori_core::activity_metrics::count(|c| &c.scans);
            #[cfg(test)]
            {
                store.changes.auto_scans.fetch_add(1, Ordering::Relaxed);
            }
            match store.scan_current().await {
                Ok(()) => *complete = revision,
                Err(e) => tracing::warn!("rescanning ROM folders: {e:#}"),
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::fs_watch::{
        Event, EventKind,
        notify::event::{CreateKind, Flag, ModifyKind, RemoveKind, RenameMode},
    };

    #[test]
    fn windows_directory_echo_keeps_real_edits_and_forced_rescans() {
        let dir = PathBuf::from("library/console.v1");
        let rom = dir.join("game.sfc");
        let write =
            |p: &PathBuf| Event::new(EventKind::Modify(ModifyKind::Any)).add_path(p.clone());
        let mut parent = None;
        assert!(!windows_directory_echo(&mut parent, &write(&rom)));
        assert!(windows_directory_echo(&mut parent, &write(&dir)));
        // A second write to the very same file is significant, as are
        // changes to files without an extension and to the directory name.
        assert!(!windows_directory_echo(&mut parent, &write(&rom)));
        assert!(!windows_directory_echo(
            &mut parent,
            &write(&dir.join("index"))
        ));
        for kind in [
            EventKind::Create(CreateKind::Any),
            EventKind::Remove(RemoveKind::Any),
            EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
        ] {
            assert!(!windows_directory_echo(&mut parent, &write(&rom)));
            let changed = Event::new(kind).add_path(dir.clone());
            assert!(!windows_directory_echo(&mut parent, &changed));
            assert!(!windows_directory_echo(&mut parent, &write(&dir)));
        }
        for hint in [
            write(&dir).set_flag(Flag::Rescan),
            write(&dir).add_path(rom.clone()),
            Event::new(EventKind::Any),
        ] {
            assert!(!windows_directory_echo(&mut parent, &write(&rom)));
            assert!(!windows_directory_echo(&mut parent, &hint));
            assert!(!windows_directory_echo(&mut parent, &write(&dir)));
        }
    }
}
