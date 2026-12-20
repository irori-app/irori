use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use irori_core::GameInfo;

use crate::romm::OwnedPathIndex;
use crate::{LibraryFile, RomEntry, State};

/// Rebuild `cur.games` in place from `cur`'s local entries, manual additions,
/// removals, and currently visible RomM entries without cloning the stored
/// `RomEntry` lists.
pub(crate) fn rebuild_games(
    cur: &mut State,
    romm_entries: &[RomEntry],
    mut build: impl FnMut(&RomEntry) -> Arc<GameInfo>,
) {
    let owned_romm = OwnedPathIndex::from_entries(romm_entries);
    let scummvm_owned: HashSet<&Path> = cur
        .added
        .iter()
        .filter(|e| e.scummvm.is_some() && !e.path.as_os_str().is_empty())
        .map(|e| e.path.as_path())
        .collect();
    let mut seen: HashSet<&str> =
        HashSet::with_capacity(cur.entries.len() + cur.added.len() + romm_entries.len());
    let mut games: Vec<Arc<GameInfo>> = cur
        .entries
        .iter()
        .map(|e| (true, e))
        .chain(cur.added.iter().map(|e| (false, e)))
        .filter(|(is_scanned, e)| {
            !cur.removed.contains(&e.path)
                && !owned_romm.shadows_local(e)
                && (!*is_scanned || !scummvm_owned.contains(e.path.as_path()))
                && seen.insert(e.app_name.as_str())
        })
        .map(|(_, e)| build(e))
        .collect();
    for entry in romm_entries {
        if seen.insert(entry.app_name.as_str()) {
            games.push(build(entry));
        }
    }
    cur.games = games;
}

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
    let folders = if merge && f.folders.is_empty() {
        std::mem::take(&mut cur.folders)
    } else {
        f.folders
    };
    *cur = State {
        entries: f.entries,
        added: f.added,
        removed: f.removed,
        folders,
        games: Vec::new(),
    };
    rebuild_games(cur, romm_entries, build);
}
