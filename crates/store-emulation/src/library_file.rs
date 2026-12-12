use std::collections::HashSet;
use std::sync::Arc;

use irori_core::GameInfo;

use crate::romm::OwnedPathIndex;
use crate::{LibraryFile, RomEntry, State};

/// Merge live in-memory edits into a startup disk load and update `cur`.
///
/// `romm_entries` contains the currently visible RomM entries (empty when
/// `iroriRomm` is off). Local scanned entries whose files or discs belong to
/// an installed RomM entry are suppressed so downloading into a folder listed
/// in `iroriRomFolders` never produces duplicate cards.
pub(crate) fn apply(
    mut f: LibraryFile,
    romm_entries: &[RomEntry],
    cur: &mut State,
    merge: bool,
    mut build: impl FnMut(&RomEntry) -> Arc<GameInfo>,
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
    let owned_romm = OwnedPathIndex::from_entries(romm_entries);
    let mut seen = HashSet::new();
    let mut games: Vec<Arc<GameInfo>> = f
        .entries
        .iter()
        .chain(&f.added)
        .filter(|e| {
            !f.removed.contains(&e.path)
                && !owned_romm.shadows_local(e)
                && seen.insert(e.app_name.clone())
        })
        .map(&mut build)
        .collect();
    for entry in romm_entries {
        if seen.insert(entry.app_name.clone()) {
            games.push(build(entry));
        }
    }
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
