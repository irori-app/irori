//! Pure path classification helpers for Wine and Proton prefix external
//! symlinks (distinguishing user-linked folders from Wine/Proton OS trees,
//! runtime library targets, and broken system binary symlinks).

use std::path::{Component, Path};

const SHELL_DIRS: &[&str] = &[
    "desktop",
    "documents",
    "downloads",
    "music",
    "pictures",
    "videos",
    "templates",
    "my documents",
    "my music",
    "my pictures",
    "my videos",
];

const SYSTEM_FILE_EXTS: &[&str] = &[
    "dll", "exe", "sys", "drv", "ocx", "cpl", "tlb", "nls", "inf", "fon", "ttf", "ttc", "otf",
    "acm", "ax", "ime", "msc", "rll", "scr", "tsp", "vxd", "so", "mui", "cat", "cab", "msi", "pyd",
    "winmd",
];

fn lower_components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

fn strip_pfx(parts: &[String]) -> &[String] {
    match parts.first().map(String::as_str) {
        Some("pfx") => parts.get(1..).unwrap_or(&[]),
        _ => parts,
    }
}

fn is_wine_system_parts(parts: &[String]) -> bool {
    let tail = strip_pfx(parts);
    matches!(tail.first().map(String::as_str), Some("dosdevices"))
        || (tail.first().map(String::as_str) == Some("drive_c")
            && matches!(
                tail.get(1).map(String::as_str),
                Some("windows" | "openxr" | "vrclient")
            ))
}

/// Returns `true` for Wine/Proton OS subtrees (`dosdevices`, `drive_c/windows`,
/// `drive_c/openxr`, `drive_c/vrclient`, with optional `pfx/` prefix) that
/// should not be descended into when scanning for user-linked folders.
pub fn is_wine_system_subtree(rel: &Path) -> bool {
    is_wine_system_parts(&lower_components(rel))
}

/// Returns `true` for Wine/Proton-managed prefix paths (`pfx`, Wine OS
/// subtrees, and default `drive_c/users/<user>/{Desktop,Documents,...}` XDG
/// shell links).
pub fn is_wine_managed_rel(rel: &Path) -> bool {
    let parts = lower_components(rel);
    if parts.as_slice() == ["pfx"] || is_wine_system_parts(&parts) {
        return true;
    }
    let tail = strip_pfx(&parts);
    tail.len() == 4
        && tail.first().map(String::as_str) == Some("drive_c")
        && tail.get(1).map(String::as_str) == Some("users")
        && tail
            .get(3)
            .is_some_and(|leaf| SHELL_DIRS.contains(&leaf.as_str()))
}

/// Returns `true` when `target` points into an OS, NixOS, Flatpak, Wine, or
/// Proton runtime tree rather than a user-managed folder.
pub fn is_wine_runtime_target(target: &Path) -> bool {
    let parts = lower_components(target);
    let head = (
        parts.first().map(String::as_str),
        parts.get(1).map(String::as_str),
        parts.get(2).map(String::as_str),
    );
    matches!(
        head,
        (Some("nix"), Some("store"), _)
            | (Some("usr"), Some("lib" | "lib64" | "lib32"), _)
            | (Some("usr"), Some("share"), Some("wine" | "fonts"))
            | (Some("app"), Some("lib" | "lib64"), _)
            | (Some("app"), Some("share"), Some("wine"))
    ) || parts.windows(2).any(|w| match w {
        [a, b] => matches!(
            (a.as_str(), b.as_str()),
            ("lib" | "lib64" | "lib32", "wine" | "dxvk" | "vkd3d")
                | ("share", "wine" | "default_pfx")
        ),
        _ => false,
    })
}

fn has_system_file_ext(rel: &Path, target: &Path) -> bool {
    [rel, target].into_iter().any(|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SYSTEM_FILE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
    })
}

/// Returns `true` when an external symlink should not be surfaced as a
/// user-created linked folder (live non-directory symlinks, Wine/Proton system
/// subtrees, Wine/Proton/NixOS runtime targets, or broken system binary links).
pub fn is_ignored_external_symlink(rel: &Path, target: &Path, target_is_dir: Option<bool>) -> bool {
    target_is_dir == Some(false)
        || is_wine_managed_rel(rel)
        || is_wine_runtime_target(target)
        || (target_is_dir.is_none() && has_system_file_ext(rel, target))
}
