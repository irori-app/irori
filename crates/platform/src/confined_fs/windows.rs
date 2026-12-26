//! Windows reparse-point check and `GetFinalPathNameByHandleW` backend.

#![expect(
    unsafe_code,
    reason = "Win32 CreateFileW/GetFileInformationByHandle/GetFinalPathNameByHandleW FFI"
)]

use std::ffi::OsStr;
use std::fs::File;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, RawHandle};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetFileInformationByHandle, GetFinalPathNameByHandleW, OPEN_EXISTING,
    VOLUME_NAME_DOS,
};

use super::{ConfinedFsError, is_within_windows_canonical_root};

#[derive(Debug)]
pub(super) struct DirHandle {
    _handle: File,
    canonical: PathBuf,
    canonical_str: String,
}

pub(super) fn dir_canonical_path(dir: &DirHandle) -> &Path {
    &dir.canonical
}

fn encode_wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn open_handle_no_reparse(path: &Path, access: u32) -> Result<File, ConfinedFsError> {
    let wide = encode_wide(path);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    // SAFETY: `wide` is NUL-terminated and lives across `CreateFileW`.
    let raw: HANDLE = unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            share,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            std::ptr::null_mut(),
        )
    };
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(ConfinedFsError::Io(std::io::Error::last_os_error()));
    }
    // SAFETY: `raw` is a newly opened Win32 handle exclusively owned here.
    Ok(unsafe { File::from_raw_handle(raw as RawHandle) })
}

fn file_attributes(file: &File) -> Result<u32, ConfinedFsError> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let raw = file.as_raw_handle() as HANDLE;
    // SAFETY: `raw` is an open handle borrowed from `file`; `info` is valid.
    let ok = unsafe { GetFileInformationByHandle(raw, &mut info) };
    if ok == 0 {
        return Err(ConfinedFsError::Io(std::io::Error::last_os_error()));
    }
    Ok(info.dwFileAttributes)
}

fn final_path_by_handle(file: &File) -> Result<String, ConfinedFsError> {
    let raw = file.as_raw_handle() as HANDLE;
    let flags = VOLUME_NAME_DOS | FILE_NAME_NORMALIZED;
    // SAFETY: querying required buffer size in UTF-16 code units.
    let needed = unsafe { GetFinalPathNameByHandleW(raw, std::ptr::null_mut(), 0, flags) };
    if needed == 0 {
        return Err(ConfinedFsError::Io(std::io::Error::last_os_error()));
    }
    let mut buf = vec![0u16; (needed as usize).saturating_add(1)];
    // SAFETY: `buf` has space for `buf.len()` UTF-16 code units.
    let written =
        unsafe { GetFinalPathNameByHandleW(raw, buf.as_mut_ptr(), buf.len() as u32, flags) };
    if written == 0 || (written as usize) >= buf.len() {
        return Err(ConfinedFsError::Io(std::io::Error::last_os_error()));
    }
    let Some(slice) = buf.get(..written as usize) else {
        return Err(ConfinedFsError::Io(std::io::Error::other(
            "GetFinalPathNameByHandleW returned out-of-bounds length",
        )));
    };
    Ok(String::from_utf16_lossy(slice))
}

pub(super) fn open_root_dir(root: &Path) -> Result<DirHandle, ConfinedFsError> {
    let meta = std::fs::symlink_metadata(root).map_err(ConfinedFsError::Io)?;
    if meta.file_type().is_symlink() {
        return Err(ConfinedFsError::SymlinkRejected(root.to_path_buf()));
    }
    let handle = open_handle_no_reparse(root, FILE_READ_ATTRIBUTES)?;
    let attrs = file_attributes(&handle)?;
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(ConfinedFsError::SymlinkRejected(root.to_path_buf()));
    }
    if (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0 {
        return Err(ConfinedFsError::NotADirectory(root.to_path_buf()));
    }
    let canonical_str = final_path_by_handle(&handle)?;
    let canonical = PathBuf::from(&canonical_str);
    Ok(DirHandle {
        _handle: handle,
        canonical,
        canonical_str,
    })
}

fn verify_dir_step(
    root_str: &str,
    step_path: &Path,
    allow_equal: bool,
) -> Result<(File, String), ConfinedFsError> {
    let handle = open_handle_no_reparse(step_path, FILE_READ_ATTRIBUTES)?;
    let attrs = file_attributes(&handle)?;
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(ConfinedFsError::SymlinkRejected(step_path.to_path_buf()));
    }
    if (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0 {
        return Err(ConfinedFsError::NotADirectory(step_path.to_path_buf()));
    }
    let final_path = final_path_by_handle(&handle)?;
    if !is_within_windows_canonical_root(root_str, &final_path, allow_equal) {
        return Err(ConfinedFsError::PathEscape(format!(
            "resolved path `{final_path}` escaped `{root_str}`"
        )));
    }
    Ok((handle, final_path))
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
    let mut cur = base.canonical.clone();
    for &seg in parents {
        cur.push(seg);
        let (_dir_handle, verified_path) = verify_dir_step(&base.canonical_str, &cur, false)?;
        cur = PathBuf::from(verified_path);
    }
    cur.push(last);
    let file = open_handle_no_reparse(&cur, GENERIC_READ)?;
    let attrs = file_attributes(&file)?;
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(ConfinedFsError::SymlinkRejected(cur));
    }
    if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
        return Err(ConfinedFsError::NotAFile(rel.to_path_buf()));
    }
    let final_path = final_path_by_handle(&file)?;
    if !is_within_windows_canonical_root(&base.canonical_str, &final_path, false) {
        return Err(ConfinedFsError::PathEscape(format!(
            "resolved file `{final_path}` escaped `{}`",
            base.canonical_str
        )));
    }
    Ok(file)
}

pub(super) fn open_dir_in(
    base: &DirHandle,
    components: &[&OsStr],
    _rel: &Path,
) -> Result<DirHandle, ConfinedFsError> {
    if components.is_empty() {
        let (handle, canonical_str) = verify_dir_step(&base.canonical_str, &base.canonical, true)?;
        return Ok(DirHandle {
            _handle: handle,
            canonical: PathBuf::from(&canonical_str),
            canonical_str,
        });
    }
    let mut cur = base.canonical.clone();
    let mut last_handle: Option<(File, String)> = None;
    for &seg in components {
        cur.push(seg);
        let (handle, verified) = verify_dir_step(&base.canonical_str, &cur, false)?;
        cur = PathBuf::from(&verified);
        last_handle = Some((handle, verified));
    }
    let Some((handle, canonical_str)) = last_handle else {
        return Err(ConfinedFsError::NotADirectory(cur));
    };
    Ok(DirHandle {
        _handle: handle,
        canonical: PathBuf::from(&canonical_str),
        canonical_str,
    })
}
