use std::collections::HashSet;
use std::sync::Arc;

use irori_core::GameInfo;

use crate::{LibraryFile, RomEntry, State};

/// Merge live in-memory edits into a startup disk load, then replace `cur`.
pub(crate) fn apply(
    mut file: LibraryFile,
    cur: &mut State,
    merge: bool,
    mut build: impl FnMut(&RomEntry) -> Arc<GameInfo>,
) {
    if merge {
        for e in &cur.entries {
            if !file.entries.iter().any(|x| x.app_name == e.app_name) {
                file.entries.push(e.clone());
            }
        }
        for e in &cur.added {
            file.removed.remove(&e.path);
            file.added.retain(|x| x.app_name != e.app_name);
            file.added.push(e.clone());
        }
        file.removed.extend(cur.removed.iter().cloned());
    }
    let mut seen = HashSet::new();
    let games = file
        .entries
        .iter()
        .chain(&file.added)
        .filter(|e| !file.removed.contains(&e.path) && seen.insert(e.app_name.clone()))
        .map(&mut build)
        .collect();
    *cur = State {
        entries: file.entries,
        added: file.added,
        removed: file.removed,
        games,
    };
}
