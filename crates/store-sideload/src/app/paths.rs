//! Install-folder path comparison and reconciliation helpers for sideloaded apps.

use std::path::{Path, PathBuf};

pub(super) fn default_install_dir(exe: &Path) -> Option<PathBuf> {
    let dir = if exe.extension().is_some_and(|e| e == "app") {
        Some(exe)
    } else {
        exe.parent()
    };
    dir.filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

fn component_eq(a: std::path::Component<'_>, b: std::path::Component<'_>) -> bool {
    #[cfg(windows)]
    {
        use std::path::Component;
        match (a, b) {
            (Component::Prefix(pa), Component::Prefix(pb)) => pa
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&pb.as_os_str().to_string_lossy()),
            (Component::Normal(na), Component::Normal(nb)) => na
                .to_string_lossy()
                .eq_ignore_ascii_case(&nb.to_string_lossy()),
            _ => a == b,
        }
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub(crate) fn paths_equal_opt(a: Option<&Path>, b: Option<&Path>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let mut ca = a.components();
            let mut cb = b.components();
            loop {
                match (ca.next(), cb.next()) {
                    (None, None) => return true,
                    (Some(x), Some(y)) if component_eq(x, y) => {}
                    _ => return false,
                }
            }
        }
        _ => false,
    }
}

fn path_starts_with(path: &Path, base: &Path) -> bool {
    strip_path_prefix(path, base).is_some()
}

fn strip_path_prefix<'a>(path: &'a Path, base: &'a Path) -> Option<Vec<std::path::Component<'a>>> {
    let mut path_iter = path.components();
    for base_comp in base.components() {
        let next = path_iter.next()?;
        if !component_eq(next, base_comp) {
            return None;
        }
    }
    Some(path_iter.collect())
}

fn strip_path_suffix(path: &Path, suffix: &[std::path::Component<'_>]) -> Option<PathBuf> {
    if suffix.is_empty() {
        return None;
    }
    let comps: Vec<_> = path.components().collect();
    if comps.len() <= suffix.len() {
        return None;
    }
    let split = comps.len() - suffix.len();
    let tail = comps.get(split..)?;
    if !tail
        .iter()
        .zip(suffix.iter())
        .all(|(a, b)| component_eq(*a, *b))
    {
        return None;
    }
    let root = comps.get(..split)?;
    // Never collapse an install folder down to a bare drive/filesystem root (`/` or `C:\`).
    if !root
        .iter()
        .any(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(root.iter().collect())
}

/// Reconcile an explicit `install_folder` after `executable` changes from
/// `old_exe` to `new_exe` without the user changing `install_folder` directly.
///
/// - If `new_exe` still lives inside `old_install_folder`, keep `old_install_folder`.
/// - If `old_exe` lived in a subfolder of `old_install_folder` (e.g.
///   `old_root/Binaries/Win64/Game.exe`) and `new_exe` preserves that relative
///   subfolder (`new_root/Binaries/Win64/Game.exe`), re-root to `Some(new_root)`.
/// - Otherwise clear to `None` so `SideloadApp::install_dir()` follows `new_exe`
///   automatically, or return `new_exe`'s folder when `keep_explicit` is set
///   (required for `launch_link` apps).
pub fn reconcile_install_folder(
    old_exe: Option<&Path>,
    new_exe: Option<&Path>,
    old_install_folder: Option<&Path>,
    keep_explicit: bool,
) -> Option<PathBuf> {
    let old_folder = old_install_folder?;
    let Some(new_exe) = new_exe else {
        return Some(old_folder.to_path_buf());
    };
    if path_starts_with(new_exe, old_folder) {
        return Some(old_folder.to_path_buf());
    }
    let new_dir = default_install_dir(new_exe);
    if let (Some(old_exe_dir), Some(new_dir_path)) =
        (old_exe.and_then(default_install_dir), new_dir.as_deref())
        && let Some(rel_sub) = strip_path_prefix(&old_exe_dir, old_folder)
        && !rel_sub.is_empty()
        && let Some(rerooted) = strip_path_suffix(new_dir_path, &rel_sub)
    {
        return Some(rerooted);
    }
    if keep_explicit { new_dir } else { None }
}
