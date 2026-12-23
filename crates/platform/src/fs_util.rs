//! Reusable filesystem helpers for domain and background-task callers.
//!
//! Keeping synchronous `std::fs` traversal and bounded file reads inside
//! `irori-platform` keeps UI and feature crates free of direct blocking I/O.

use std::io::{ErrorKind, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Result of reading a UTF-8 file with a strict byte ceiling.
#[derive(Debug)]
pub enum BoundedRead {
    Ok(String),
    NotFound,
    TooLarge,
    Err(std::io::Error),
}

/// Visible subdirectories and matching files in one directory, sorted
/// case-insensitively.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DirListing {
    pub dirs: Vec<(String, PathBuf)>,
    pub files: Vec<(String, PathBuf)>,
}

/// Read a UTF-8 text file of at most `max_bytes`.
pub fn read_string_bounded(path: &Path, max_bytes: u64) -> BoundedRead {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return BoundedRead::NotFound,
        Err(e) => return BoundedRead::Err(e),
        Ok(meta) if meta.len() > max_bytes => return BoundedRead::TooLarge,
        Ok(_) => {}
    }
    match std::fs::read_to_string(path) {
        Ok(text) => BoundedRead::Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => BoundedRead::NotFound,
        Err(e) => BoundedRead::Err(e),
    }
}

/// Read a UTF-8 text file into a string.
pub fn read_to_string(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

/// Read raw bytes from `path`, returning `None` if reading fails.
pub fn read_bytes_optional(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

/// Read up to the final `max_bytes` of `path`, returning `(bytes, truncated)`
/// where `truncated` is true when bytes before the tail were skipped.
pub fn read_file_tail(path: &Path, max_bytes: u64) -> Option<(Vec<u8>, bool)> {
    let mut file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let start = meta.len().saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity((meta.len() - start).min(max_bytes) as usize);
    file.read_to_end(&mut buf).ok()?;
    Some((buf, start > 0))
}

/// Return up to `limit` most recently modified `*.log` files directly inside
/// `dir`, newest first.
pub fn list_recent_log_files(dir: &Path, limit: usize) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("log") {
                return None;
            }
            let mtime = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some((mtime, p))
        })
        .collect();
    irori_core::util::sort_by_key(&mut files, |b| std::cmp::Reverse(b.0));
    files.into_iter().take(limit).map(|(_, p)| p).collect()
}

/// Return `Some(true)` if `path` exists as a directory, `Some(false)` if it
/// exists as a non-directory, or `None` if metadata cannot be read.
pub fn is_existing_dir(path: &Path) -> Option<bool> {
    Some(std::fs::metadata(path).ok()?.is_dir())
}

/// File length in bytes, or `0` if metadata cannot be read.
pub fn file_len_or_zero(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// Canonical path when resolution succeeds, otherwise `path` unchanged.
pub fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Non-symlink direct subdirectories of `dir`.
pub fn direct_subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .map(|e| e.path())
        .collect()
}

/// Whether `dir` can be read and contains at least one entry.
pub fn dir_has_any_entry(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

/// List visible (non-dotfile) subdirectories and optionally matching files in
/// `dir`, sorted case-insensitively.
pub fn list_visible_entries(
    dir: &Path,
    extensions: Option<&[&str]>,
) -> std::io::Result<DirListing> {
    let entries = std::fs::read_dir(dir)?;
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            dirs.push((name, path));
        } else if let Some(exts) = extensions
            && path.is_file()
        {
            let lower = name.to_ascii_lowercase();
            let matches = exts.iter().any(|ext| {
                if ext.starts_with('.') {
                    lower.ends_with(ext)
                } else {
                    path.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case(ext))
                }
            });
            if matches {
                files.push((name, path));
            }
        }
    }
    dirs.sort_by_key(|(name, _)| name.to_ascii_lowercase());
    files.sort_by_key(|(name, _)| name.to_ascii_lowercase());
    Ok(DirListing { dirs, files })
}

/// List regular files in `dir` whose UTF-8 filename ends with `suffix`,
/// returning `(filename, path)` pairs.
pub fn list_regular_files_with_suffix(dir: &Path, suffix: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !name.ends_with(suffix) || !entry.file_type().ok()?.is_file() {
                return None;
            }
            Some((name, entry.path()))
        })
        .collect()
}

/// Remove `path`, ignoring `ErrorKind::NotFound`.
pub fn remove_file_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Walk `dir` up to `max_depth` (skipping symlinks and directories where
/// `skip_dir(lower_name)` is true) and collect `(path, depth)` for regular
/// files matching `match_file(lower_name)`.
pub fn collect_files_recursive_filtered(
    dir: &Path,
    max_depth: usize,
    max_dir_entries: usize,
    skip_dir: &impl Fn(&str) -> bool,
    match_file: &impl Fn(&str) -> bool,
) -> Vec<(PathBuf, usize)> {
    let mut out = Vec::new();
    collect_recursive_inner(
        dir,
        0,
        max_depth,
        max_dir_entries,
        skip_dir,
        match_file,
        &mut out,
    );
    out
}

fn collect_recursive_inner(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    max_dir_entries: usize,
    skip_dir: &impl Fn(&str) -> bool,
    match_file: &impl Fn(&str) -> bool,
    out: &mut Vec<(PathBuf, usize)>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(max_dir_entries) {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if kind.is_dir() && !skip_dir(&lower) {
            collect_recursive_inner(
                &path,
                depth + 1,
                max_depth,
                max_dir_entries,
                skip_dir,
                match_file,
                out,
            );
        } else if kind.is_file() && match_file(&lower) {
            out.push((path, depth));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_read_handles_missing_ok_and_oversized() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.txt");
        assert!(matches!(
            read_string_bounded(&missing, 64),
            BoundedRead::NotFound
        ));

        let small = dir.path().join("ok.txt");
        std::fs::write(&small, "hello").unwrap();
        assert!(matches!(
            read_string_bounded(&small, 64),
            BoundedRead::Ok(ref s) if s == "hello"
        ));
        assert!(matches!(
            read_string_bounded(&small, 3),
            BoundedRead::TooLarge
        ));
    }

    #[test]
    fn list_visible_entries_hides_dotfiles_and_filters_extensions() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Beta")).unwrap();
        std::fs::create_dir(dir.path().join("alpha")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("game.iso"), b"x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();

        let listed = list_visible_entries(dir.path(), Some(&["iso"])).unwrap();
        let dir_names: Vec<&str> = listed.dirs.iter().map(|(n, _)| n.as_str()).collect();
        let file_names: Vec<&str> = listed.files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(dir_names, vec!["alpha", "Beta"]);
        assert_eq!(file_names, vec!["game.iso"]);
    }

    #[test]
    fn remove_file_if_exists_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("temp.json");
        std::fs::write(&file, "{}").unwrap();
        remove_file_if_exists(&file).unwrap();
        assert!(!file.exists());
        remove_file_if_exists(&file).unwrap();
    }

    #[test]
    fn read_file_tail_truncates_when_larger_than_limit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.log");
        std::fs::write(&file, b"0123456789").unwrap();
        assert_eq!(read_file_tail(&file, 4), Some((b"6789".to_vec(), true)));
        assert_eq!(
            read_file_tail(&file, 64),
            Some((b"0123456789".to_vec(), false))
        );
    }
}
