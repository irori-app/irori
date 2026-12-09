//! eXoIF support: discovering Interactive Fiction story files (`.z5`, `.z8`,
//! `.z3`, `.z4`, `.ulx`, `.gblorb`, `.zblorb`, `.t3`, `.gam`, ...) for
//! Gargoyle.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::ExoEntryMeta;

/// Maximum filesystem entries inspected while locating a title's story file.
const MAX_SCAN_ENTRIES: usize = 512;

/// Interactive Fiction story file extensions supported by Gargoyle, ordered by
/// preference when a folder contains multiple candidate files.
pub const STORY_EXTENSIONS: &[&str] = &[
    "gblorb", "zblorb", "blb", "ulx", "z8", "z5", "z4", "z3", "z6", "z7", "z2", "z1", "t3", "gam",
    "taf", "a3c", "acd", "hex", "mag", "saga", "jacl", "j2", "l9", "sna", "cas", "d$$",
];

/// Priority rank of an IF story file extension (lower is preferred).
fn extension_rank(path: &Path) -> Option<usize> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    STORY_EXTENSIONS.iter().position(|known| *known == ext)
}

/// Whether `path` has a recognized Interactive Fiction story file extension.
pub fn is_story_file(path: &Path) -> bool {
    extension_rank(path).is_some()
}

/// Locate the primary Interactive Fiction story file inside `game_dir` (falling
/// back to `config_dir`), searching up to two directory levels deep.
pub fn find_story_file(game_dir: &Path, config_dir: &Path) -> Option<PathBuf> {
    find_story_in_dir(game_dir).or_else(|| find_story_in_dir(config_dir))
}

fn find_story_in_dir(root: &Path) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut visited = 0usize;
    let mut candidates: Vec<(usize, usize, PathBuf)> = Vec::new();

    while let Some((dir, depth)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = read.flatten().collect();
        irori_core::util::sort_by_key(&mut entries, |e| e.file_name());
        for entry in entries {
            visited += 1;
            if visited > MAX_SCAN_ENTRIES {
                break;
            }
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if ft.is_file() {
                if let Some(rank) = extension_rank(&path) {
                    candidates.push((depth, rank, path));
                }
            } else if ft.is_dir() && depth < 2 {
                stack.push((path, depth + 1));
            }
        }
    }

    irori_core::util::sort_by(&mut candidates, |a, b| {
        a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2))
    });
    candidates.into_iter().next().map(|(_, _, path)| path)
}

/// Resolve the story file Gargoyle should open for `exo`.
pub fn resolve_launch_target(exo: &ExoEntryMeta) -> Result<PathBuf> {
    let target = find_story_file(&exo.game_dir, &exo.config_dir).with_context(|| {
        format!(
            "No Interactive Fiction story file (.z5, .z8, .ulx, .gblorb, .zblorb, .t3, .gam) was found in {}",
            exo.game_dir.display()
        )
    })?;
    let root_canon = std::fs::canonicalize(&exo.exo_root)
        .with_context(|| format!("resolving {}", exo.exo_root.display()))?;
    let target_canon = std::fs::canonicalize(&target)
        .with_context(|| format!("resolving {}", target.display()))?;
    if !target_canon.starts_with(&root_canon) {
        bail!(
            "Refusing to open Interactive Fiction story outside collection root: {}",
            target.display()
        );
    }
    Ok(target)
}
