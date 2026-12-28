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
        let mut watcher = match fs_watch::subscribe(move |event| {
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
