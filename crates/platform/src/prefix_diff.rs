//! Wine prefix and install-container directory diffing for offline installers.
//!
//! Captures existing game folders before an offline installer runs and diffs
//! newly created non-empty folders afterward, skipping Wine built-in system
//! directories and promoting nested runtime folders (`DOSBOX/`, `ScummVM/`,
//! `bin/`) back up to the enclosing game directory.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use irori_core::{GameId, Runner};

const WINE_BUILTINS: &[&str] = &[
    "common files",
    "internet explorer",
    "windows media player",
    "windows mail",
    "windows nt",
    "windows defender",
    "windows photo viewer",
    "windows portable devices",
    "windows sidebar",
    "msbuild",
    "reference assemblies",
    "wine",
];

/// Canonicalized folder snapshot captured before an offline installer runs.
#[derive(Debug, Default, Clone)]
pub struct PrefixDirSnapshot {
    prefix_game_dirs: HashSet<PathBuf>,
    container_dirs: HashSet<PathBuf>,
}

impl PrefixDirSnapshot {
    /// Snapshot existing game directories inside `prefix`'s `drive_c` and
    /// optionally inside `container_dir`. Blocking; call off the UI thread.
    pub fn capture(prefix: &Path, container_dir: Option<&Path>) -> Self {
        Self {
            prefix_game_dirs: prefix_container_roots(prefix)
                .into_iter()
                .flat_map(|root| snapshot_subdirs(&root))
                .collect(),
            container_dirs: container_dir.map(snapshot_subdirs).unwrap_or_default(),
        }
    }

    /// Newly created non-empty game folders inside `prefix`'s `drive_c`,
    /// excluding built-in Wine directories. Blocking.
    pub fn new_prefix_game_dirs(&self, prefix: &Path) -> Vec<PathBuf> {
        prefix_container_roots(prefix)
            .into_iter()
            .flat_map(|root| new_nonempty_subdirs(&root, &self.prefix_game_dirs))
            .filter(|p| !WINE_BUILTINS.contains(&folder_name(p).to_ascii_lowercase().as_str()))
            .collect()
    }

    /// Newly created non-empty folders inside `container_dir`. Blocking.
    pub fn new_container_dirs(&self, container_dir: &Path) -> Vec<PathBuf> {
        if !container_dir.is_dir() {
            return Vec::new();
        }
        new_nonempty_subdirs(container_dir, &self.container_dirs)
    }
}

/// Normalize a detected install folder (promoting `DOSBOX/`, `ScummVM/`,
/// `bin/`, etc., and locating enclosing GOG `goggame-*.info` roots) and return
/// `(normalized_folder, canonical_dedup_key)` when the normalized folder exists
/// as a directory. Blocking.
pub fn normalize_detected_install_folder(
    folder: PathBuf,
    id: &GameId,
    prefix: &Path,
    container_dir: Option<&Path>,
) -> Option<(PathBuf, PathBuf)> {
    let normalized = normalize_install_folder(folder, id, prefix, container_dir);
    normalized.is_dir().then(|| {
        let key = canonical_or_self(&normalized);
        (normalized, key)
    })
}

/// Whether `dir` contains GOG's `goggame-<app_name>.info` manifest.
pub fn has_gog_product_info(dir: &Path, app_name: &str) -> bool {
    let info = format!("goggame-{app_name}.info");
    dir.join(&info).is_file()
        || dir.join("game").join(&info).is_file()
        || dir.join("Contents/Resources").join(&info).is_file()
}

fn wine_root(prefix: &Path) -> Option<PathBuf> {
    if prefix.join("drive_c").is_dir() {
        Some(prefix.to_path_buf())
    } else {
        let pfx = prefix.join("pfx");
        pfx.join("drive_c").is_dir().then_some(pfx)
    }
}

fn prefix_container_roots(prefix: &Path) -> Vec<PathBuf> {
    let Some(root) = wine_root(prefix) else {
        return Vec::new();
    };
    direct_subdirs(&root.join("drive_c"))
        .into_iter()
        .filter(|p| {
            matches!(
                folder_name(p).to_ascii_lowercase().as_str(),
                "gog games" | "games" | "program files" | "program files (x86)"
            )
        })
        .collect()
}

fn direct_subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .map(|e| e.path())
        .collect()
}

fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn snapshot_subdirs(dir: &Path) -> HashSet<PathBuf> {
    direct_subdirs(dir)
        .into_iter()
        .map(|p| canonical_or_self(&p))
        .collect()
}

fn has_any_entry(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

fn new_nonempty_subdirs(dir: &Path, existing: &HashSet<PathBuf>) -> Vec<PathBuf> {
    direct_subdirs(dir)
        .into_iter()
        .filter(|p| !existing.contains(&canonical_or_self(p)) && has_any_entry(p))
        .collect()
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn normalize_install_folder(
    mut folder: PathBuf,
    id: &GameId,
    prefix: &Path,
    container_dir: Option<&Path>,
) -> PathBuf {
    let canon_prefix = canonical_or_self(prefix);
    let canon_container = container_dir.map(canonical_or_self);
    let is_stop_root = |p: &Path| {
        let canon = canonical_or_self(p);
        canon == canon_prefix
            || canon_container.as_deref() == Some(canon.as_path())
            || matches!(
                folder_name(p).to_ascii_lowercase().as_str(),
                "drive_c"
                    | "games"
                    | "gog games"
                    | "program files"
                    | "program files (x86)"
                    | "users"
            )
    };

    if id.runner == Runner::Gog && !has_gog_product_info(&folder, &id.app_name) {
        let mut cursor = folder.as_path();
        for _ in 0..3 {
            let Some(parent) = cursor.parent().filter(|p| !is_stop_root(p)) else {
                break;
            };
            if has_gog_product_info(parent, &id.app_name) {
                return parent.to_path_buf();
            }
            cursor = parent;
        }
    }

    for _ in 0..2 {
        let runtime_sub = matches!(
            folder_name(&folder).to_ascii_lowercase().as_str(),
            "dosbox" | "scummvm" | "bin" | "bin64" | "bin32" | "win64" | "win32" | "x64" | "x86"
        );
        let Some(parent) = runtime_sub
            .then(|| folder.parent())
            .flatten()
            .filter(|p| !is_stop_root(p))
        else {
            break;
        };
        folder = parent.to_path_buf();
    }

    folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_diffs_new_nonempty_game_dirs_and_skips_wine_builtins() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("prefix");
        let pf = prefix.join("drive_c/Program Files");
        std::fs::create_dir_all(pf.join("ExistingGame")).unwrap();
        std::fs::write(pf.join("ExistingGame/old.exe"), b"MZ").unwrap();

        let snap = PrefixDirSnapshot::capture(&prefix, None);

        std::fs::create_dir_all(pf.join("Common Files")).unwrap();
        std::fs::write(pf.join("Common Files/dll.dll"), b"MZ").unwrap();
        std::fs::create_dir_all(pf.join("EmptyDir")).unwrap();
        std::fs::create_dir_all(pf.join("NewGame")).unwrap();
        std::fs::write(pf.join("NewGame/game.exe"), b"MZ").unwrap();

        let new_dirs = snap.new_prefix_game_dirs(&prefix);
        assert_eq!(new_dirs, vec![pf.join("NewGame")]);
    }

    #[test]
    fn normalize_promotes_dosbox_subfolder_to_game_root() {
        let tmp = tempfile::tempdir().unwrap();
        let prefix = tmp.path().join("prefix");
        let game = prefix.join("drive_c/Games/Duke");
        let dosbox = game.join("DOSBOX");
        std::fs::create_dir_all(&dosbox).unwrap();

        let (normalized, _) = normalize_detected_install_folder(
            dosbox,
            &GameId::new(Runner::Zoom, "duke"),
            &prefix,
            None,
        )
        .unwrap();
        assert_eq!(normalized, game);
    }
}
