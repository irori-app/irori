//! Coalesce extension and pack edits without polling the filesystem.
use anyhow::Result;
use irori_core_io::fs_watch::{self, EventKind, RecursiveMode, WatchGuard};
use std::path::Path;
use tokio::sync::watch;

pub fn edits(dir: &Path) -> Result<(WatchGuard, watch::Receiver<()>)> {
    let (tx, rx) = watch::channel(());
    let mut guard = fs_watch::subscribe(move |event| {
        if !matches!(event.kind, EventKind::Access(_)) {
            tx.send_replace(());
        }
    })?;
    guard.watch(dir, RecursiveMode::Recursive)?;
    Ok((guard, rx))
}
