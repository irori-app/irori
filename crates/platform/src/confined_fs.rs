//! TOCTOU-free read-only filesystem opening confined to an allowed root.
//!
//! Used by `irori-extensions` (`host.fs.*`) without introducing `unsafe` into
//! `#![forbid(unsafe_code)]` crates:
//!
//! - **Unix** ([`unix`]): pins the root directory as an open `OwnedFd`
//!   (`O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`) and traverses every
//!   relative component with `openat(2)` + `O_NOFOLLOW`, rejecting symlinks
//!   (both intermediate directories and leaf entries), `..` parent traversal,
//!   and non-regular files (such as FIFOs or device nodes).
//! - **Windows** ([`windows`]): opens handles with
//!   `FILE_FLAG_OPEN_REPARSE_POINT`, verifies via `GetFileInformationByHandle`
//!   that no reparse point (symlink or junction) is traversed, and verifies
//!   `GetFinalPathNameByHandleW` stays strictly within the canonical root.

use std::ffi::OsStr;
use std::fmt;
use std::fs::File;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::ffi::OsStr;
    use std::fs::File;
    use std::path::{Path, PathBuf};

    use super::ConfinedFsError;

    #[derive(Debug)]
    pub(super) struct DirHandle {
        canonical: PathBuf,
    }

    pub(super) fn dir_canonical_path(dir: &DirHandle) -> &Path {
        &dir.canonical
    }

    pub(super) fn open_root_dir(_root: &Path) -> Result<DirHandle, ConfinedFsError> {
        Err(ConfinedFsError::InvalidRoot(
            "confined filesystem opening is unsupported on this OS".into(),
        ))
    }

    pub(super) fn open_file_in(
        _base: &DirHandle,
        _components: &[&OsStr],
        _rel: &Path,
    ) -> Result<File, ConfinedFsError> {
        Err(ConfinedFsError::InvalidRoot(
            "confined filesystem opening is unsupported on this OS".into(),
        ))
    }

    pub(super) fn open_dir_in(
        _base: &DirHandle,
        _components: &[&OsStr],
        _rel: &Path,
    ) -> Result<DirHandle, ConfinedFsError> {
        Err(ConfinedFsError::InvalidRoot(
            "confined filesystem opening is unsupported on this OS".into(),
        ))
    }
}

#[cfg(test)]
mod tests;

/// Failure returned when opening a read-only file or directory inside a
/// confined root.
#[derive(Debug)]
pub enum ConfinedFsError {
    /// The root path is invalid (not absolute, contains `..`, or contains NUL).
    InvalidRoot(String),
    /// The requested path attempts to escape the root or uses invalid syntax.
    PathEscape(String),
    /// A symlink or Windows reparse point was encountered during traversal.
    SymlinkRejected(PathBuf),
    /// Expected a regular file, but found a directory or special file.
    NotAFile(PathBuf),
    /// Expected a directory, but found a non-directory entry.
    NotADirectory(PathBuf),
    /// File exceeded the caller's byte cap.
    FileTooLarge {
        path: PathBuf,
        size: u64,
        limit: u64,
    },
    /// Underlying OS I/O error.
    Io(std::io::Error),
}

impl fmt::Display for ConfinedFsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRoot(msg) => write!(f, "invalid confined root: {msg}"),
            Self::PathEscape(msg) => write!(f, "path escapes confined root: {msg}"),
            Self::SymlinkRejected(p) => {
                write!(f, "symlink or reparse point rejected: {}", p.display())
            }
            Self::NotAFile(p) => write!(f, "target is not a regular file: {}", p.display()),
            Self::NotADirectory(p) => write!(f, "target is not a directory: {}", p.display()),
            Self::FileTooLarge { path, size, limit } => write!(
                f,
                "file {} ({size} bytes) exceeds limit of {limit} bytes",
                path.display()
            ),
            Self::Io(err) => write!(f, "confined filesystem I/O error: {err}"),
        }
    }
}

impl std::error::Error for ConfinedFsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

/// An open read-only handle to a verified directory root (or confined
/// subdirectory) supporting TOCTOU-free relative opens.
#[derive(Debug)]
pub struct ConfinedDir {
    inner: imp::DirHandle,
}

impl ConfinedDir {
    /// Open and pin `root` as a confined read-only directory.
    ///
    /// Rejects non-absolute paths, `..` components, symlinks/reparse points at
    /// `root` itself, and non-directories.
    pub fn open_root(root: &Path) -> Result<Self, ConfinedFsError> {
        validate_root_path(root)?;
        let inner = imp::open_root_dir(root)?;
        Ok(Self { inner })
    }

    /// Open a nested regular file read-only relative to this directory without
    /// following symlinks or allowing `..` traversal.
    pub fn open_file(&self, rel: &Path) -> Result<File, ConfinedFsError> {
        let components = validate_relative_components(rel, false)?;
        imp::open_file_in(&self.inner, &components, rel)
    }

    /// Open a nested subdirectory read-only relative to this directory without
    /// following symlinks or allowing `..` traversal.
    pub fn open_dir(&self, rel: &Path) -> Result<Self, ConfinedFsError> {
        let components = validate_relative_components(rel, true)?;
        let inner = imp::open_dir_in(&self.inner, &components, rel)?;
        Ok(Self { inner })
    }

    /// Read a nested regular file relative to this directory up to `max_bytes`.
    pub fn read_file_bounded(
        &self,
        rel: &Path,
        max_bytes: u64,
    ) -> Result<Vec<u8>, ConfinedFsError> {
        let file = self.open_file(rel)?;
        let meta = file.metadata().map_err(ConfinedFsError::Io)?;
        if meta.len() > max_bytes {
            return Err(ConfinedFsError::FileTooLarge {
                path: rel.to_path_buf(),
                size: meta.len(),
                limit: max_bytes,
            });
        }
        let cap = usize::try_from(meta.len().min(max_bytes)).unwrap_or(0);
        let mut buf = Vec::with_capacity(cap);
        let take_limit = max_bytes.saturating_add(1);
        file.take(take_limit)
            .read_to_end(&mut buf)
            .map_err(ConfinedFsError::Io)?;
        if (buf.len() as u64) > max_bytes {
            return Err(ConfinedFsError::FileTooLarge {
                path: rel.to_path_buf(),
                size: buf.len() as u64,
                limit: max_bytes,
            });
        }
        Ok(buf)
    }

    /// Verified canonical path of this confined directory.
    pub fn canonical_path(&self) -> &Path {
        imp::dir_canonical_path(&self.inner)
    }

    /// Borrow the underlying open directory file descriptor on Unix.
    #[cfg(unix)]
    pub fn as_fd(&self) -> std::os::unix::io::BorrowedFd<'_> {
        imp::dir_as_fd(&self.inner)
    }
}

/// Open a regular file read-only at `rel` inside `root` without TOCTOU races
/// or symlink traversal.
pub fn open_readonly_file(root: &Path, rel: &Path) -> Result<File, ConfinedFsError> {
    ConfinedDir::open_root(root)?.open_file(rel)
}

/// Open a directory read-only at `rel` inside `root` without TOCTOU races or
/// symlink traversal.
pub fn open_readonly_dir(root: &Path, rel: &Path) -> Result<ConfinedDir, ConfinedFsError> {
    ConfinedDir::open_root(root)?.open_dir(rel)
}

/// Read a regular file at `rel` inside `root` up to `max_bytes` without TOCTOU
/// races or symlink traversal.
pub fn read_readonly_file_bounded(
    root: &Path,
    rel: &Path,
    max_bytes: u64,
) -> Result<Vec<u8>, ConfinedFsError> {
    ConfinedDir::open_root(root)?.read_file_bounded(rel, max_bytes)
}

fn validate_root_path(root: &Path) -> Result<(), ConfinedFsError> {
    if root.as_os_str().is_empty() {
        return Err(ConfinedFsError::InvalidRoot("root path is empty".into()));
    }
    if !root.is_absolute() {
        return Err(ConfinedFsError::InvalidRoot(format!(
            "root path must be absolute: {}",
            root.display()
        )));
    }
    if root.to_string_lossy().contains('\0') {
        return Err(ConfinedFsError::InvalidRoot(
            "root path contains NUL byte".into(),
        ));
    }
    if root.components().any(|c| c == Component::ParentDir) {
        return Err(ConfinedFsError::InvalidRoot(format!(
            "root path must not contain '..': {}",
            root.display()
        )));
    }
    Ok(())
}

/// Validate that `rel` is a clean relative path containing only normal
/// components (and optional `.`), rejecting absolute paths, drive prefixes,
/// `..` parent traversal, and embedded NUL bytes.
pub(crate) fn validate_relative_components(
    rel: &Path,
    allow_empty: bool,
) -> Result<Vec<&OsStr>, ConfinedFsError> {
    if rel.to_string_lossy().contains('\0') {
        return Err(ConfinedFsError::PathEscape(
            "relative path contains NUL byte".into(),
        ));
    }
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                if seg.is_empty() || seg.to_string_lossy().contains('\0') {
                    return Err(ConfinedFsError::PathEscape(
                        "invalid empty or NUL path segment".into(),
                    ));
                }
                parts.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(ConfinedFsError::PathEscape(format!(
                    "parent traversal '..' is forbidden: {}",
                    rel.display()
                )));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(ConfinedFsError::PathEscape(format!(
                    "absolute or prefixed path is forbidden: {}",
                    rel.display()
                )));
            }
        }
    }
    if !allow_empty && parts.is_empty() {
        return Err(ConfinedFsError::PathEscape(
            "relative file path must not be empty".into(),
        ));
    }
    Ok(parts)
}

/// Strip a Windows extended-length prefix (`\\?\`) and normalize `/` to `\`.
pub(crate) fn normalize_windows_final_path(path: &str) -> String {
    let stripped = path.strip_prefix(r"\\?\").unwrap_or(path);
    let normalized = stripped.replace('/', r"\");
    normalized.trim_end_matches('\\').to_string()
}

/// Verify that `candidate` (as returned by `GetFinalPathNameByHandleW`) equals
/// `root` (when `allow_equal` is true) or is strictly inside `root` on a
/// backslash boundary, using ASCII case-insensitive comparison.
pub fn is_within_windows_canonical_root(root: &str, candidate: &str, allow_equal: bool) -> bool {
    let root_norm = normalize_windows_final_path(root);
    let cand_norm = normalize_windows_final_path(candidate);
    if root_norm.is_empty() || cand_norm.is_empty() {
        return false;
    }
    if cand_norm.eq_ignore_ascii_case(&root_norm) {
        return allow_equal;
    }
    if cand_norm.len() <= root_norm.len() {
        return false;
    }
    let Some(prefix) = cand_norm.get(..root_norm.len()) else {
        return false;
    };
    let Some(rest) = cand_norm.get(root_norm.len()..) else {
        return false;
    };
    prefix.eq_ignore_ascii_case(&root_norm) && rest.starts_with('\\')
}
