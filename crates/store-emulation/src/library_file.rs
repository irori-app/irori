use std::collections::HashSet;
use std::sync::Arc;

use irori_core::GameInfo;

use crate::{LibraryFile, RomEntry, State};

/// Merge live in-memory edits into a startup disk load and update `cur`.
pub(crate) fn apply(
    mut f: LibraryFile,
    cur: &mut State,
    merge: bool,
    build: impl FnMut(&RomEntry) -> Arc<GameInfo>,
) {
    if merge {
        for e in &cur.entries {
            if !f.entries.iter().any(|x| x.app_name == e.app_name) {
                f.entries.push(e.clone());
            }
        }
        for e in &cur.added {
            f.removed.remove(&e.path);
            f.added.retain(|x| x.app_name != e.app_name);
            f.added.push(e.clone());
        }
        f.removed.extend(cur.removed.iter().cloned());
        f.added.retain(|x| !f.removed.contains(&x.path));
    }
    let mut seen = HashSet::new();
    let keep = |e: &&RomEntry| !f.removed.contains(&e.path) && seen.insert(e.app_name.clone());
    let games = f
        .entries
        .iter()
        .chain(&f.added)
        .filter(keep)
        .map(build)
        .collect();
    let folders = if merge && f.folders.is_empty() {
        cur.folders.clone()
    } else {
        f.folders
    };
    *cur = State {
        entries: f.entries,
        added: f.added,
        removed: f.removed,
        folders,
        games,
    };
}
