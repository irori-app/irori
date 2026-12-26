//! Unix TOCTOU-free `openat(2)` + `O_NOFOLLOW` traversal backend.

#![expect(
    unsafe_code,
    reason = "POSIX open(2)/openat(2) with O_NOFOLLOW for TOCTOU-free confined traversal"
)]

use std::ffi::{CString, OsStr, c_char, c_int};
use std::fs::File;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::io::{AsFd as _, AsRawFd as _, BorrowedFd, FromRawFd as _, OwnedFd};
use std::path::{Path, PathBuf};

use super::ConfinedFsError;

const O_RDONLY: c_int = 0;

#[cfg(target_os = "linux")]
const O_CLOEXEC: c_int = 0x80000;
#[cfg(target_os = "linux")]
const O_NONBLOCK: c_int = 0x800;
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    )
))]
const O_DIRECTORY: c_int = 0x4000;
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    )
))]
const O_NOFOLLOW: c_int = 0x8000;
#[cfg(all(
    target_os = "linux",
    not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    ))
))]
const O_DIRECTORY: c_int = 0x10000;
#[cfg(all(
    target_os = "linux",
    not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    ))
))]
const O_NOFOLLOW: c_int = 0x20000;
#[cfg(target_os = "linux")]
const ELOOP: i32 = 40;

#[cfg(target_os = "macos")]
const O_CLOEXEC: c_int = 0x0100_0000;
#[cfg(target_os = "macos")]
const O_NONBLOCK: c_int = 0x0004;
#[cfg(target_os = "macos")]
const O_DIRECTORY: c_int = 0x0010_0000;
#[cfg(target_os = "macos")]
const O_NOFOLLOW: c_int = 0x0100;
#[cfg(target_os = "macos")]
const ELOOP: i32 = 62;

const ENOTDIR: i32 = 20;
const EISDIR: i32 = 21;

unsafe extern "C" {
    fn open(pathname: *const c_char, flags: c_int, ...) -> c_int;
    fn openat(dirfd: c_int, pathname: *const c_char, flags: c_int, ...) -> c_int;
}

#[derive(Debug)]
pub(super) struct DirHandle {
    fd: OwnedFd,
    canonical: PathBuf,
}

pub(super) fn dir_canonical_path(dir: &DirHandle) -> &Path {
    &dir.canonical
}

pub(super) fn dir_as_fd(dir: &DirHandle) -> BorrowedFd<'_> {
    dir.fd.as_fd()
}

fn os_str_to_cstring(s: &OsStr) -> Result<CString, ConfinedFsError> {
    CString::new(s.as_bytes()).map_err(|_| {
        ConfinedFsError::PathEscape("path component contains interior NUL byte".into())
    })
}

fn openat_fd(dirfd: c_int, seg: &OsStr, flags: c_int) -> std::io::Result<OwnedFd> {
    let c_seg = CString::new(seg.as_bytes()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path component contains NUL",
        )
    })?;
    // SAFETY: `dirfd` is an open directory descriptor, `c_seg` is a valid
    // NUL-terminated C string, and `flags` never includes `O_CREAT`.
    let raw = unsafe { openat(dirfd, c_seg.as_ptr(), flags) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `raw` is a newly created valid file descriptor owned here.
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

fn classify_dir_open_error(err: std::io::Error, path: &Path) -> ConfinedFsError {
    match err.raw_os_error() {
        Some(code) if code == ELOOP => ConfinedFsError::SymlinkRejected(path.to_path_buf()),
        Some(code) if code == ENOTDIR => {
            // Linux and POSIX return `ENOTDIR` when `O_DIRECTORY | O_NOFOLLOW`
            // hits a symlink (a symlink inode is not a directory). The open has
            // already failed closed; refine the error kind for callers.
            if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
                ConfinedFsError::SymlinkRejected(path.to_path_buf())
            } else {
                ConfinedFsError::NotADirectory(path.to_path_buf())
            }
        }
        _ => ConfinedFsError::Io(err),
    }
}

fn classify_file_open_error(err: std::io::Error, path: &Path) -> ConfinedFsError {
    match err.raw_os_error() {
        Some(code) if code == ELOOP => ConfinedFsError::SymlinkRejected(path.to_path_buf()),
        Some(code) if code == EISDIR => ConfinedFsError::NotAFile(path.to_path_buf()),
        _ => ConfinedFsError::Io(err),
    }
}

pub(super) fn open_root_dir(root: &Path) -> Result<DirHandle, ConfinedFsError> {
    let meta = std::fs::symlink_metadata(root).map_err(ConfinedFsError::Io)?;
    if meta.file_type().is_symlink() {
        return Err(ConfinedFsError::SymlinkRejected(root.to_path_buf()));
    }
    if !meta.is_dir() {
        return Err(ConfinedFsError::NotADirectory(root.to_path_buf()));
    }
    let canonical = std::fs::canonicalize(root).map_err(ConfinedFsError::Io)?;
    let c_root = os_str_to_cstring(canonical.as_os_str())?;
    let flags = O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC;
    // SAFETY: `c_root` is a valid NUL-terminated path and `flags` has no `O_CREAT`.
    let raw = unsafe { open(c_root.as_ptr(), flags) };
    if raw < 0 {
        return Err(classify_dir_open_error(
            std::io::Error::last_os_error(),
            root,
        ));
    }
    // SAFETY: `raw` is a valid freshly opened directory file descriptor.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    Ok(DirHandle { fd, canonical })
}

fn walk_dir_components(
    base: &DirHandle,
    components: &[&OsStr],
) -> Result<(Option<OwnedFd>, PathBuf), ConfinedFsError> {
    let mut owned: Option<OwnedFd> = None;
    let mut traversed = base.canonical.clone();
    let flags = O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC;
    for &seg in components {
        traversed.push(seg);
        let cur_fd = owned
            .as_ref()
            .map_or(base.fd.as_raw_fd(), |f| f.as_raw_fd());
        let next =
            openat_fd(cur_fd, seg, flags).map_err(|e| classify_dir_open_error(e, &traversed))?;
        owned = Some(next);
    }
    Ok((owned, traversed))
}

pub(super) fn open_file_in(
    base: &DirHandle,
    components: &[&OsStr],
    rel: &Path,
) -> Result<File, ConfinedFsError> {
    let Some((&last, parents)) = components.split_last() else {
        return Err(ConfinedFsError::PathEscape(
            "relative file path must not be empty".into(),
        ));
    };
    let (parent_fd, mut full_path) = walk_dir_components(base, parents)?;
    full_path.push(last);
    let dirfd = parent_fd
        .as_ref()
        .map_or(base.fd.as_raw_fd(), |f| f.as_raw_fd());
    // Include `O_NONBLOCK` so opening a FIFO cannot block the calling thread
    // before the regular-file check below rejects it.
    let flags = O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK;
    let fd = openat_fd(dirfd, last, flags).map_err(|e| classify_file_open_error(e, &full_path))?;
    let file = File::from(fd);
    let meta = file.metadata().map_err(ConfinedFsError::Io)?;
    if !meta.file_type().is_file() {
        return Err(ConfinedFsError::NotAFile(rel.to_path_buf()));
    }
    Ok(file)
}

pub(super) fn open_dir_in(
    base: &DirHandle,
    components: &[&OsStr],
    _rel: &Path,
) -> Result<DirHandle, ConfinedFsError> {
    if components.is_empty() {
        let flags = O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC;
        let fd = openat_fd(base.fd.as_raw_fd(), OsStr::new("."), flags)
            .map_err(|e| classify_dir_open_error(e, &base.canonical))?;
        return Ok(DirHandle {
            fd,
            canonical: base.canonical.clone(),
        });
    }
    let (owned, canonical) = walk_dir_components(base, components)?;
    let Some(fd) = owned else {
        return Err(ConfinedFsError::NotADirectory(canonical));
    };
    Ok(DirHandle { fd, canonical })
}
