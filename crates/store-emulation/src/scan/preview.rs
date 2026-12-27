//! Preview scanning for user-picked folders and multi-file drops, with
//! optional inline console overrides.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use irori_engines::systems;

use super::{RomEntry, ScanCache, app_name_of, is_game_like, scan};
use crate::names;

/// Preview an explicit list of dropped files (or folders) as emulated ROM
/// entries, optionally forcing every item to `system_override`.
pub(crate) fn preview_files_for_system(
    files: &[PathBuf],
    base_overrides: &std::collections::HashMap<PathBuf, String>,
    playlists: &Path,
    system_override: Option<&str>,
) -> (Vec<RomEntry>, usize) {
    let forced = system_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(systems::get);
    let mut entries = Vec::new();
    let mut unrecognized = 0usize;
    let mut seen = HashSet::new();
    for path in files {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        if meta.is_dir() {
            let mut overrides = base_overrides.clone();
            if let Some(sys) = forced {
                overrides.insert(path.clone(), sys.id.clone());
            }
            let scanned = scan(
                std::slice::from_ref(path),
                &overrides,
                &ScanCache::default(),
                playlists,
                &|_| {},
            );
            entries.extend(scanned.entries);
            unrecognized += scanned.unrecognized;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let folder_hint = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| systems::by_folder(&n.to_string_lossy()));
        let detected = forced.or_else(|| systems::detect(path, folder_hint));
        let Some(system) = detected else {
            if is_game_like(path) {
                unrecognized += 1;
            }
            continue;
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parsed = names::parse(&stem);
        let own_title = system
            .takes_disc_image(path)
            .then(|| systems::image_title(system, path))
            .flatten();
        entries.push(RomEntry {
            app_name: app_name_of(&system.id, path),
            system: system.id.clone(),
            title: own_title.unwrap_or(parsed.title),
            tags: parsed.tags,
            path: path.clone(),
            discs: Vec::new(),
            size: meta.len(),
            stem,
            root: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            exo: None,
            romm: None,
            scummvm: None,
        });
    }
    (entries, unrecognized)
}
