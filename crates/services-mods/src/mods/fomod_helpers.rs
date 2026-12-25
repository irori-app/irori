//! File-index and FOMOD condition helpers for mod installation and conflict detection.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use irori_mods::fomod::{self, ModuleConfig};
use irori_mods::{ModLibrary, ModList, layout};

/// File paths provided by enabled mods (preserving original spelling and
/// respecting per-file exclusions), optionally omitting a mod being replaced
/// so a previously mis-laid-out install cannot anchor its own update.
pub(super) fn enabled_mod_paths(
    lib: &ModLibrary,
    list: &ModList,
    exclude_id: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    for m in list
        .mods
        .iter()
        .filter(|m| m.enabled && exclude_id != Some(m.id.as_str()))
    {
        if let Ok(files) = lib.index(&m.id) {
            out.extend(effective_mod_files(files, list.disabled_files.get(&m.id)));
        }
    }
    out
}

/// Drop per-file exclusions recorded in `ModList::disabled_files` from a mod's
/// indexed paths so conflict detection matches what deployment actually places.
pub(super) fn effective_mod_files(
    files: Vec<String>,
    excluded: Option<&Vec<String>>,
) -> Vec<String> {
    let Some(excluded) = excluded.filter(|e| !e.is_empty()) else {
        return files;
    };
    let set: HashSet<String> = excluded
        .iter()
        .map(|p| p.replace('\\', "/").to_ascii_lowercase())
        .collect();
    files
        .into_iter()
        .filter(|rel| !set.contains(&rel.replace('\\', "/").to_ascii_lowercase()))
        .collect()
}

/// Every enabled mod's files, lower-cased.
pub(super) fn enabled_files(lib: &ModLibrary) -> Result<HashSet<String>> {
    let list = lib.load()?;
    let mut out = HashSet::new();
    for m in list.mods.iter().filter(|m| m.enabled) {
        out.extend(lib.index(&m.id)?.into_iter().map(|f| f.to_lowercase()));
    }
    Ok(out)
}

/// Which files an installer's conditions name are present: in the game's
/// data folder (or root) or an enabled mod.
pub(super) fn present_files(
    config: &ModuleConfig,
    game_dir: &Path,
    lib: &ModLibrary,
) -> Arc<HashSet<String>> {
    fn collect(c: &fomod::Condition, out: &mut Vec<String>) {
        match c {
            fomod::Condition::All(v) | fomod::Condition::Any(v) => {
                v.iter().for_each(|c| collect(c, out))
            }
            fomod::Condition::File { path, .. } => out.push(path.clone()),
            _ => {}
        }
    }
    let mut asked = Vec::new();
    for step in &config.steps {
        collect(&step.visible, &mut asked);
        for g in &step.groups {
            for p in &g.plugins {
                if let fomod::PluginKind::Depends { patterns, .. } = &p.kind {
                    patterns.iter().for_each(|(c, _)| collect(c, &mut asked));
                }
            }
        }
    }
    config
        .conditional
        .iter()
        .for_each(|(c, _)| collect(c, &mut asked));
    let prefix = layout::data_dir(game_dir).unwrap_or_default();
    let mod_files = enabled_files(lib).unwrap_or_default();
    let mut aligner = irori_mods::CaseAligner::new(game_dir);
    let present = asked
        .into_iter()
        .filter(|path| {
            let rel = layout::prefixed(&prefix, path);
            game_dir.join(aligner.align(&rel)).is_file() || mod_files.contains(&rel.to_lowercase())
        })
        .map(|p| p.to_lowercase())
        .collect();
    Arc::new(present)
}
