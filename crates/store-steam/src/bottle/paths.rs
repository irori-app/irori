//! Windows-to-POSIX path translation and library folder discovery inside a
//! Wine or CrossOver bottle via `<bottle>/dosdevices/`.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use irori_runtime::vdf;

use super::steam_dir_in_bottle;

/// Locate `<bottle>/drive_c` (via `dosdevices/c:` symlink if present, else `drive_c`).
pub(super) fn drive_c_dir(bottle_prefix: &Path) -> Option<PathBuf> {
    if let Some(mapped) = resolve_dos_drive(bottle_prefix, 'c')
        && mapped.is_dir()
    {
        return Some(mapped);
    }
    let direct = resolve_existing_segments(bottle_prefix, &["drive_c"])?;
    direct.is_dir().then_some(direct)
}

/// Resolve `<bottle>/dosdevices/<letter>:` to its host POSIX root directory.
///
/// Falls back to `<bottle>/drive_c` for `C:` and `/` for `Z:` when the
/// `dosdevices` entry has not been created yet (useful for fixtures and
/// minimal prefixes). Unknown drive letters without a `dosdevices` link
/// return `None`.
fn resolve_dos_drive(bottle_prefix: &Path, drive_letter: char) -> Option<PathBuf> {
    let lower = drive_letter.to_ascii_lowercase();
    if !lower.is_ascii_lowercase() {
        return None;
    }
    // Wine's `dosdevices/<letter>:` links only exist on Unix; on Windows,
    // `Path::join("c:")` interprets `"c:"` as a drive prefix and drops
    // `dosdevices` altogether.
    #[cfg(unix)]
    {
        let dosdevices = bottle_prefix.join("dosdevices");
        let link_name = format!("{lower}:");
        let link_path = dosdevices.join(&link_name);

        if let Ok(meta) = std::fs::symlink_metadata(&link_path) {
            if meta.file_type().is_symlink() {
                let target = std::fs::read_link(&link_path).ok()?;
                let resolved = if target.is_absolute() {
                    normalize_lexical(&target)
                } else {
                    normalize_lexical(&dosdevices.join(target))
                };
                return Some(resolved);
            }
            if meta.is_dir() {
                return Some(link_path);
            }
            return None;
        }
    }

    match lower {
        'c' => {
            let direct = resolve_existing_segments(bottle_prefix, &["drive_c"])?;
            direct.is_dir().then_some(direct)
        }
        'z' => Some(PathBuf::from("/")),
        _ => None,
    }
}

/// Lexically normalize `.` and `..` in an already-trusted symlink target
/// (such as Wine's standard `dosdevices/c: -> ../drive_c`).
#[cfg(unix)]
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Translate a Windows path inside `bottle_prefix` (such as
/// `C:\Program Files (x86)\Steam` or `D:\SteamLibrary`) to its host POSIX path
/// via `<bottle>/dosdevices/`.
///
/// Rejects UNC/device paths, drive-relative paths (`C:foo`), NUL bytes, and
/// any `..` traversal segment. Resolves existing directory segments
/// case-insensitively so case-sensitive filesystems (Linux CI, case-sensitive
/// APFS) locate Windows paths accurately.
pub fn windows_to_posix(bottle_prefix: &Path, win_path: &str) -> Option<PathBuf> {
    let trimmed = win_path.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    // Reject UNC (`\\server\share`) and Windows device paths (`\\?\...`, `\\.\...`).
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return None;
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let drive = char::from(bytes[0]);
    let rest = trimmed.get(2..)?;

    // Reject drive-relative paths like `C:Windows` without a leading separator.
    if !rest.is_empty() && !rest.starts_with('\\') && !rest.starts_with('/') {
        return None;
    }

    let mut segments = Vec::new();
    for part in rest.split(['\\', '/']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        segments.push(part);
    }

    let root = resolve_dos_drive(bottle_prefix, drive)?;
    Some(resolve_case_insensitive(&root, &segments))
}

/// Walk `segments` starting from `root`, resolving each existing segment to its
/// canonical on-disk casing via `read_dir` (so both case-sensitive and
/// case-insensitive filesystems such as APFS and NTFS return the real directory
/// entry names) and appending any non-existent tail segments verbatim.
pub fn resolve_case_insensitive(root: &Path, segments: &[&str]) -> PathBuf {
    let mut current = root.to_path_buf();
    let mut missing = false;
    for segment in segments {
        if missing {
            current.push(segment);
            continue;
        }
        if let Some(matched) = find_entry_case_insensitive(&current, segment) {
            current = matched;
        } else {
            missing = true;
            current.push(segment);
        }
    }
    current
}

/// Like [`resolve_case_insensitive`], but returns `None` if any segment does
/// not exist on disk.
pub(super) fn resolve_existing_segments(root: &Path, segments: &[&str]) -> Option<PathBuf> {
    let mut current = root.to_path_buf();
    for segment in segments {
        current = find_entry_case_insensitive(&current, segment)?;
    }
    Some(current)
}

fn find_entry_case_insensitive(dir: &Path, wanted: &str) -> Option<PathBuf> {
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            let mut matches: Vec<PathBuf> = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name == wanted {
                    return Some(entry.path());
                }
                if name.to_string_lossy().eq_ignore_ascii_case(wanted) {
                    matches.push(entry.path());
                }
            }
            matches.sort();
            matches.into_iter().next()
        }
        Err(_) => {
            // Fall back to direct lookup when a parent directory is traversable
            // but not listable (for example execute-only system dirs on macOS).
            let exact = dir.join(wanted);
            exact.exists().then_some(exact)
        }
    }
}

/// All existing Steam library roots inside `bottle_prefix`: the bottle's own
/// Windows Steam directory plus every valid folder listed in its
/// `steamapps/libraryfolders.vdf`, translated to host POSIX paths and
/// deduplicated by canonical path.
pub fn bottle_libraries(bottle_prefix: &Path) -> Vec<PathBuf> {
    let Some(steam_dir) = steam_dir_in_bottle(bottle_prefix) else {
        return Vec::new();
    };
    let mut candidates = vec![steam_dir.clone()];
    if let Some(vdf_path) =
        resolve_existing_segments(&steam_dir, &["steamapps", "libraryfolders.vdf"])
        && let Ok(text) = std::fs::read_to_string(&vdf_path)
    {
        for raw in vdf::library_folders(&vdf::parse(&text)) {
            let raw_str = raw.to_string_lossy();
            if let Some(posix) = windows_to_posix(bottle_prefix, &raw_str) {
                candidates.push(posix);
            }
        }
    }

    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|dir| resolve_existing_segments(dir, &["steamapps"]).is_some_and(|p| p.is_dir()))
        .filter(|dir| seen.insert(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone())))
        .collect()
}

/// Convert a host POSIX path to a Windows path inside `bottle_prefix` (`C:\...`
/// when under `drive_c`, else `Z:\...` for other absolute POSIX paths).
pub fn posix_to_windows(bottle_prefix: &Path, path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let canonical_path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(drive_c) = drive_c_dir(bottle_prefix) {
        let canonical_c = std::fs::canonicalize(&drive_c).unwrap_or(drive_c);
        if let Ok(rel) = canonical_path.strip_prefix(&canonical_c) {
            return Some(format_windows_path('C', rel));
        }
    }
    let rel = canonical_path.strip_prefix("/").ok()?;
    Some(format_windows_path('Z', rel))
}

fn format_windows_path(drive: char, rel: &Path) -> String {
    let mut out = format!("{drive}:\\");
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    out.push_str(&parts.join("\\"));
    out
}
