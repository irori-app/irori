//! Opt-in Linux/Unix case-alias symlinks beside deployed mod folders.
//!
//! Some Windows modding tools and games (e.g. Bethesda titles or legacy DLLs)
//! hardcode lowercase paths such as `data/meshes` on case-sensitive Linux
//! filesystems while the game folder spells them `Data/Meshes`. When enabled,
//! [`create_case_aliases`] creates sibling lowercase symlinks for directories
//! whose names contain uppercase ASCII letters and returns their relative
//! paths so the deployment manifest can track and cleanly remove them in
//! [`remove_case_aliases`], even after a crash.

#[cfg(unix)]
use std::collections::BTreeSet;
use std::path::Path;

use irori_core_io::archive_guard;

use crate::fsutil::join_rel;

/// Create sibling lowercase symlinks for existing uppercase-named directories
/// inside `game_dir` (top-level, one level under `Data` if present, and every
/// deployed directory in `extra_dirs`). Returns `/`-separated relative paths
/// of newly created symlinks so the caller can persist them in the manifest.
#[cfg(unix)]
pub fn create_case_aliases(game_dir: &Path, extra_dirs: &[String]) -> Vec<String> {
    let mut candidates: BTreeSet<String> = BTreeSet::new();

    // Top-level directories in game_dir and one level inside `Data/` (if any).
    if let Ok(read) = std::fs::read_dir(game_dir) {
        for entry in read.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if has_ascii_upper(&name) {
                candidates.insert(name.clone());
            }
            if name.eq_ignore_ascii_case("data")
                && let Ok(sub) = std::fs::read_dir(entry.path())
            {
                for child in sub.flatten() {
                    if !child.file_type().is_ok_and(|t| t.is_dir()) {
                        continue;
                    }
                    let child_name = child.file_name().to_string_lossy().into_owned();
                    if has_ascii_upper(&child_name) {
                        candidates.insert(format!("{name}/{child_name}"));
                    }
                }
            }
        }
    }

    // Any directory created or touched by deployed mods.
    for dir in extra_dirs {
        let mut prefix = String::new();
        for seg in dir.split('/').filter(|s| !s.is_empty()) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            if has_ascii_upper(seg) {
                candidates.insert(prefix.clone());
            }
        }
    }

    let mut created = Vec::new();
    for rel in candidates {
        if archive_guard::relative_entry_path(Path::new(&rel)).is_none() {
            continue;
        }
        let target_path = join_rel(game_dir, &rel);
        if !target_path.is_dir() {
            continue;
        }
        let (parent_rel, leaf) = match rel.rsplit_once('/') {
            Some((p, l)) => (Some(p), l),
            None => (None, rel.as_str()),
        };
        let lower_leaf = leaf.to_ascii_lowercase();
        if lower_leaf == leaf {
            continue;
        }
        let alias_rel = match parent_rel {
            Some(p) => format!("{p}/{lower_leaf}"),
            None => lower_leaf,
        };
        let alias_path = join_rel(game_dir, &alias_rel);
        if alias_path.symlink_metadata().is_ok() {
            continue;
        }
        match std::os::unix::fs::symlink(leaf, &alias_path) {
            Ok(()) => created.push(alias_rel),
            Err(e) => {
                tracing::warn!(
                    "creating case-alias symlink {} -> {}: {e}",
                    alias_path.display(),
                    leaf
                );
            }
        }
    }
    created
}

/// Non-Unix platforms have case-insensitive default filesystems; no-op.
#[cfg(not(unix))]
pub fn create_case_aliases(_game_dir: &Path, _extra_dirs: &[String]) -> Vec<String> {
    Vec::new()
}

/// Remove every case-alias symlink recorded in a deployment manifest.
/// Verifies each entry is a safe relative path AND is actually a symlink, so
/// real game directories or files are never touched.
pub fn remove_case_aliases(game_dir: &Path, aliases: &[String]) {
    // Reverse order removes deeper aliases before parent aliases.
    for rel in aliases.iter().rev() {
        if archive_guard::relative_entry_path(Path::new(rel)).is_none() {
            continue;
        }
        let path = join_rel(game_dir, rel);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        if let Err(e) = std::fs::remove_file(&path) {
            tracing::warn!("removing case-alias symlink {}: {e}", path.display());
        }
    }
}

#[cfg(unix)]
fn has_ascii_upper(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_uppercase())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn creates_and_cleans_manifest_tracked_aliases_without_touching_real_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path();
        std::fs::create_dir_all(game.join("Data/Meshes")).unwrap();
        std::fs::create_dir_all(game.join("Data/Textures")).unwrap();
        // Existing real directory `data/textures` should NOT be overwritten or deleted.
        std::fs::create_dir_all(game.join("Data/textures")).unwrap();
        std::fs::write(game.join("Data/textures/keep.txt"), b"keep").unwrap();

        let aliases = create_case_aliases(game, &["Data/Meshes".into()]);
        assert!(aliases.contains(&"data".to_string()));
        assert!(aliases.contains(&"Data/meshes".to_string()));
        assert!(!aliases.contains(&"Data/textures".to_string()));

        assert!(
            game.join("data")
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            game.join("Data/meshes")
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink()
        );

        remove_case_aliases(game, &aliases);
        assert!(game.join("data").symlink_metadata().is_err());
        assert!(game.join("Data/meshes").symlink_metadata().is_err());
        // Real directories remain completely intact.
        assert!(game.join("Data/Meshes").is_dir());
        assert!(game.join("Data/textures/keep.txt").is_file());
    }
}
