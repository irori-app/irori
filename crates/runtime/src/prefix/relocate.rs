//! Repair absolute symlinks inside a Wine/Proton prefix after a portable
//! folder or home directory moves on disk.
//!
//! `umu-run` can leave an absolute `<prefix>/pfx -> /old/path/prefix` symlink,
//! and Wine creates user-folder links (`drive_c/users/<user>/Documents`, etc.)
//! pointing at the `$HOME` active when the prefix was created. Running this
//! pass before layout validation keeps moved prefixes intact without triggering
//! re-initialization.

use std::path::{Path, PathBuf};

/// Repair stale symlinks inside `prefix` using the process's recorded home
/// relocation history.
pub(super) fn repair_prefix_links(prefix: &Path) {
    repair_prefix_links_with(prefix, irori_core_io::relocation::remap_home_path);
}

#[cfg(unix)]
pub(super) fn repair_prefix_links_with(
    prefix: &Path,
    remap_home: impl Fn(&Path) -> Option<PathBuf>,
) {
    if !prefix.is_dir() {
        return;
    }

    // 1. `<prefix>/pfx` symlink left pointing at an old absolute path by umu.
    let pfx = prefix.join("pfx");
    if super::holds_windows(prefix)
        && std::fs::symlink_metadata(&pfx).is_ok_and(|m| m.file_type().is_symlink())
    {
        let points_to_self = matches!(
            (pfx.canonicalize(), prefix.canonicalize()),
            (Ok(a), Ok(b)) if a == b
        );
        if !points_to_self {
            replace_symlink(&pfx, Path::new("."));
        }
    }

    // 2. Dangling absolute `dosdevices/c:` symlinks (`.../drive_c` -> `../drive_c`).
    for root in [prefix.to_path_buf(), pfx.clone()] {
        if std::fs::symlink_metadata(&root).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        repair_drive_c_link(&root);
        repair_user_folder_links(&root, &remap_home);
    }
}

#[cfg(not(unix))]
pub(super) fn repair_prefix_links_with(
    _prefix: &Path,
    _remap_home: impl Fn(&Path) -> Option<PathBuf>,
) {
}

#[cfg(unix)]
fn repair_drive_c_link(wine_dir: &Path) {
    let drive_c = wine_dir.join("drive_c");
    if !drive_c.is_dir() {
        return;
    }
    let link = wine_dir.join("dosdevices/c:");
    if !std::fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink()) {
        return;
    }
    let Ok(target) = std::fs::read_link(&link) else {
        return;
    };
    if target.is_absolute()
        && !target.exists()
        && target.file_name().is_some_and(|n| n == "drive_c")
    {
        replace_symlink(&link, Path::new("../drive_c"));
    }
}

#[cfg(unix)]
fn repair_user_folder_links(wine_dir: &Path, remap_home: &impl Fn(&Path) -> Option<PathBuf>) {
    let users_dir = wine_dir.join("drive_c/users");
    let Ok(users) = std::fs::read_dir(&users_dir) else {
        return;
    };
    for user_entry in users.flatten() {
        if !user_entry
            .file_type()
            .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
        {
            continue;
        }
        let Ok(children) = std::fs::read_dir(user_entry.path()) else {
            continue;
        };
        for child in children.flatten() {
            if !child.file_type().is_ok_and(|ft| ft.is_symlink()) {
                continue;
            }
            let link = child.path();
            let Ok(target) = std::fs::read_link(&link) else {
                continue;
            };
            if let Some(remapped) = remap_home(&target)
                && remapped != target
            {
                if !remapped.exists()
                    && let Err(e) = std::fs::create_dir_all(&remapped)
                {
                    tracing::warn!(
                        "creating relocated Wine user folder {}: {e}",
                        remapped.display()
                    );
                }
                replace_symlink(&link, &remapped);
            }
        }
    }
}

#[cfg(unix)]
fn replace_symlink(link: &Path, new_target: &Path) {
    if let Err(e) = std::fs::remove_file(link) {
        tracing::warn!("removing stale prefix symlink {}: {e}", link.display());
        return;
    }
    if let Err(e) = std::os::unix::fs::symlink(new_target, link) {
        tracing::warn!(
            "recreating prefix symlink {} -> {}: {e}",
            link.display(),
            new_target.display()
        );
    } else {
        tracing::info!(
            "repaired relocated prefix symlink {} -> {}",
            link.display(),
            new_target.display()
        );
    }
}
