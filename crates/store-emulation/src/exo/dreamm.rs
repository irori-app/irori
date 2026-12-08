//! eXoDREAMM support: resolving extracted LucasArts game directories for
//! Aaron Giles's DREAMM emulator.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::ExoEntryMeta;

/// Resolve the directory DREAMM should launch for `exo`.
///
/// If `exo.game_dir` wraps the game inside a single nested folder (with no
/// sibling files), descends into that folder so DREAMM auto-detects the title
/// immediately.
pub fn resolve_launch_target(exo: &ExoEntryMeta) -> Result<PathBuf> {
    if !exo.game_dir.is_dir() {
        bail!(
            "eXoDREAMM game folder {} was not found",
            exo.game_dir.display()
        );
    }
    let root_canon = std::fs::canonicalize(&exo.exo_root)
        .with_context(|| format!("resolving {}", exo.exo_root.display()))?;
    let target = unwrap_single_subdir(&exo.game_dir);
    let target_canon = std::fs::canonicalize(&target)
        .with_context(|| format!("resolving {}", target.display()))?;
    if !target_canon.starts_with(&root_canon) {
        bail!(
            "Refusing to launch eXoDREAMM game outside collection root: {}",
            target.display()
        );
    }
    Ok(target)
}

fn unwrap_single_subdir(dir: &Path) -> PathBuf {
    let Ok(read) = std::fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let mut only_dir: Option<PathBuf> = None;
    for entry in read.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file() {
            return dir.to_path_buf();
        }
        if ft.is_dir() {
            if only_dir.is_some() {
                return dir.to_path_buf();
            }
            only_dir = Some(entry.path());
        }
    }
    only_dir.unwrap_or_else(|| dir.to_path_buf())
}
