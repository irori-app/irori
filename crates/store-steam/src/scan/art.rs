use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::LocalArt;

/// Map one Steam `librarycache` filename to `(slot_index, preference_rank)`.
/// Lower `preference_rank` wins; within the same rank, newer mtime wins.
fn classify(name: &OsStr) -> Option<(usize, usize)> {
    match name.to_str()? {
        "library_600x900_2x.jpg" => Some((0, 0)),
        "library_600x900.jpg" => Some((0, 1)),
        "library_capsule.jpg" => Some((0, 2)),
        "library_hero_2x.jpg" => Some((1, 0)),
        "library_hero.jpg" => Some((1, 1)),
        "library_logo_2x.png" => Some((2, 0)),
        "logo.png" => Some((2, 1)),
        "library_header_2x.jpg" => Some((3, 0)),
        "header_2x.jpg" => Some((3, 1)),
        "library_header.jpg" => Some((3, 2)),
        "header.jpg" => Some((3, 3)),
        // Steam stores its small client icon as <40 hex digits>.jpg.
        name if name.strip_suffix(".jpg").is_some_and(|stem| {
            stem.len() == 40 && stem.bytes().all(|b| b.is_ascii_hexdigit())
        }) =>
        {
            Some((4, 0))
        }
        _ => None,
    }
}

/// The cached art of `app_id`. Blocking: one folder listing per app.
pub(crate) fn local_art(steam_dir: &Path, app_id: &str) -> LocalArt {
    let root = steam_dir.join("appcache").join("librarycache").join(app_id);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return LocalArt::default();
    };
    let mut best: [Option<(usize, SystemTime, PathBuf)>; 5] = Default::default();
    let mut consider = |entry: std::fs::DirEntry| {
        let Some((slot_idx, rank)) = classify(&entry.file_name()) else {
            return;
        };
        let Some(slot) = best.get_mut(slot_idx) else {
            return;
        };
        if let Some((best_rank, _, _)) = slot.as_ref()
            && rank > *best_rank
        {
            return;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(UNIX_EPOCH);
        let replace = match slot.as_ref() {
            None => true,
            Some((best_rank, best_mod, _)) => {
                rank < *best_rank || (rank == *best_rank && modified >= *best_mod)
            }
        };
        if replace {
            *slot = Some((rank, modified, entry.path()));
        }
    };
    for entry in entries.flatten() {
        let is_dir = match entry.file_type() {
            Ok(ft) if ft.is_symlink() => entry.path().is_dir(),
            Ok(ft) => ft.is_dir(),
            Err(_) => entry.path().is_dir(),
        };
        if is_dir {
            for inner in std::fs::read_dir(entry.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                consider(inner);
            }
        } else {
            consider(entry);
        }
    }
    let [cover, hero, logo, header, icon] = best.map(|slot| slot.map(|(_, _, path)| path));
    LocalArt {
        cover,
        hero,
        logo,
        header,
        icon,
    }
}
