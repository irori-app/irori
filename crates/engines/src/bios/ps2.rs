//! PlayStation 2 BIOS image detection and companion-file staging, matching
//! PCSX2's `BiosTools.cpp` and `CDVD.cpp`.
//!
//! PCSX2 accepts any 4–8 MiB file in its BIOS directory regardless of filename
//! or extension as long as it contains a PS2 `ROMDIR` table with `RESET` and
//! `ROMVER` entries. Console dumps (such as `biosdrain` / PS2 BIOS Dumper) also
//! ship sibling `.rom1`, `.rom2`, `.erom`, `.mec`, and `.nvm` files next to the
//! primary `.rom0` / `.bin` image.

use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result};

use super::{LinkReport, MAX_BIOS_SIZE, record_source_dir};

/// PCSX2's `MIN_BIOS_SIZE` (`pcsx2/ps2/BiosTools.cpp`).
pub(super) const MIN_PS2_BIOS_SIZE: u64 = 4 << 20;
/// PCSX2's `MAX_BIOS_SIZE` (`pcsx2/ps2/BiosTools.cpp`).
pub(super) const MAX_PS2_BIOS_SIZE: u64 = 8 << 20;

/// Each `romdir` entry is 16 bytes: `fileName[10]`, `extInfoSize: u16`, `fileSize: u32`.
const DIRENTRY_SIZE: usize = 16;
/// Length of the `ROMVER` string PCSX2 reads (`romver[14]`).
const ROMVER_LEN: u64 = 14;
/// Streaming read chunk (multiple of `DIRENTRY_SIZE`).
const READ_CHUNK: usize = 64 * 1024;

/// Read-only companion extensions matched by sharing the primary file's stem.
const READONLY_STEM_EXTS: &[&str] = &["rom1", "rom2", "erom", "mec"];
/// Read-only companion extensions PCSX2 also probes appended to the primary filename
/// (e.g. `scph39001.bin.rom1`, `BiosTools.cpp::LoadExtraRom`).
const READONLY_APPEND_EXTS: &[&str] = &["rom1", "rom2"];

/// Whether `path` (of byte length `size`) is a PlayStation 2 BIOS image
/// according to PCSX2's `FindBiosImage` / `LoadBiosVersion` rules:
/// - size within 4 MiB..=8 MiB;
/// - contains a 16-byte-aligned `ROMDIR` table starting at `"RESET"` that lists
///   a `"ROMVER"` entry whose 14-byte payload fits within the file.
///
/// Secondary `.rom1` images (also 4 MiB) and dumper `.diff` files lack `RESET`
/// + `ROMVER` and return `false`.
pub(super) fn is_ps2_bios_image(path: &Path, size: u64) -> bool {
    if !(MIN_PS2_BIOS_SIZE..=MAX_PS2_BIOS_SIZE).contains(&size) {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = vec![0u8; READ_CHUNK];
    let mut carry = [0u8; DIRENTRY_SIZE];
    let mut carry_len = 0usize;
    let mut in_romdir = false;
    let mut file_offset: u64 = 0;

    loop {
        let Ok(n) = file.read(&mut buf) else {
            return false;
        };
        if n == 0 {
            return false;
        }
        let mut pos = 0usize;
        if carry_len > 0 {
            let take = (DIRENTRY_SIZE - carry_len).min(n);
            let (Some(dst), Some(src)) =
                (carry.get_mut(carry_len..carry_len + take), buf.get(..take))
            else {
                return false;
            };
            dst.copy_from_slice(src);
            carry_len += take;
            pos = take;
            if carry_len == DIRENTRY_SIZE {
                carry_len = 0;
                if step_romdir(&carry, size, &mut in_romdir, &mut file_offset) {
                    return true;
                }
            }
        }
        while pos + DIRENTRY_SIZE <= n {
            let Some(entry) = buf.get(pos..pos + DIRENTRY_SIZE) else {
                return false;
            };
            if step_romdir(entry, size, &mut in_romdir, &mut file_offset) {
                return true;
            }
            pos += DIRENTRY_SIZE;
        }
        let rem = n - pos;
        if rem > 0 {
            let (Some(dst), Some(src)) = (carry.get_mut(..rem), buf.get(pos..n)) else {
                return false;
            };
            dst.copy_from_slice(src);
            carry_len = rem;
        }
    }
}

/// Inspect one 16-byte `romdir` slot. Returns `true` once `"ROMVER"` is verified
/// inside a table that began with `"RESET"`.
fn step_romdir(entry: &[u8], file_size: u64, in_romdir: &mut bool, file_offset: &mut u64) -> bool {
    let (Some(name), Some(size_bytes)) = (entry.get(0..10), entry.get(12..16)) else {
        return false;
    };
    let Ok(size_arr): Result<[u8; 4], _> = size_bytes.try_into() else {
        return false;
    };
    let entry_size = u64::from(u32::from_le_bytes(size_arr));

    if !*in_romdir {
        if name == b"RESET\0\0\0\0\0" {
            *in_romdir = true;
            *file_offset = align16(entry_size);
        }
        return false;
    }

    // End of `romdir`: empty name or non-NUL-terminated 10-byte name.
    if name.first().copied() == Some(0) || !name.contains(&0) {
        *in_romdir = false;
        *file_offset = 0;
        return false;
    }

    if name == b"ROMVER\0\0\0\0"
        && file_offset
            .checked_add(ROMVER_LEN)
            .is_some_and(|end| end <= file_size)
    {
        return true;
    }

    let aligned = align16(entry_size);
    match file_offset.checked_add(aligned) {
        Some(next) => *file_offset = next,
        None => {
            *in_romdir = false;
            *file_offset = 0;
        }
    }
    false
}

fn align16(n: u64) -> u64 {
    n.saturating_add(0x0f) & !0x0f
}

/// Extensions that are never raw PS2 BIOS images, skipped before probing 4–8 MiB
/// files for a `ROMDIR` header.
pub(super) fn is_non_bios_extension(lower_name: &str) -> bool {
    [
        ".zip",
        ".7z",
        ".rar",
        ".gz",
        ".xz",
        ".bz2",
        ".zst",
        ".tar",
        ".iso",
        ".chd",
        ".cso",
        ".cue",
        ".rvz",
        ".wia",
        ".gcz",
        ".txt",
        ".md",
        ".inf",
        ".log",
        ".json",
        ".xml",
        ".cfg",
        ".ini",
        ".png",
        ".jpg",
        ".jpeg",
        ".webp",
        ".bmp",
        ".svg",
        ".pdf",
        ".exe",
        ".dll",
        ".so",
        ".dylib",
        ".appimage",
    ]
    .iter()
    .any(|ext| lower_name.ends_with(ext))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompanionKind {
    /// Read-only firmware/controller companion (`.rom1`, `.rom2`, `.erom`, `.mec`).
    ReadOnly,
    /// Writable NVRAM companion (`.nvm`): copy once if absent, never symlink/hardlink.
    WritableNvm,
}

fn classify_companion(
    candidate_name: &str,
    primary_name: &str,
    primary_stem: &str,
) -> Option<CompanionKind> {
    if candidate_name.eq_ignore_ascii_case(primary_name) {
        return None;
    }
    if let Some((stem, ext)) = candidate_name.rsplit_once('.') {
        if stem.eq_ignore_ascii_case(primary_stem) {
            if ext.eq_ignore_ascii_case("nvm") {
                return Some(CompanionKind::WritableNvm);
            }
            if READONLY_STEM_EXTS
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
            {
                return Some(CompanionKind::ReadOnly);
            }
        }
        if stem.eq_ignore_ascii_case(primary_name)
            && READONLY_APPEND_EXTS
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        {
            return Some(CompanionKind::ReadOnly);
        }
    }
    None
}

/// Stage sibling PS2 BIOS companion files (`.rom1`, `.rom2`, `.erom`, `.mec`,
/// `.nvm`) sitting beside `primary_src` into `dest_dir`.
///
/// Read-only companions are linked via `link_fn`; `.nvm` is copied once when
/// absent because PCSX2 opens it read-write (`r+b`/`w+b`) for OSD settings, so
/// symlinking or hardlinking it would mutate the user's source folder or fail
/// inside read-only Flatpak mounts.
pub(super) fn stage_companions(
    primary_src: &Path,
    dest_dir: &Path,
    link_fn: fn(&Path, &Path) -> std::io::Result<()>,
    report: &mut LinkReport,
) -> Result<()> {
    let Some(src_dir) = primary_src.parent() else {
        return Ok(());
    };
    if std::fs::canonicalize(src_dir).ok() == std::fs::canonicalize(dest_dir).ok() {
        return Ok(());
    }
    let Some(primary_name) = primary_src.file_name().map(|n| n.to_string_lossy()) else {
        return Ok(());
    };
    let Some(primary_stem) = primary_src.file_stem().map(|s| s.to_string_lossy()) else {
        return Ok(());
    };
    let Ok(entries) = std::fs::read_dir(src_dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let src = entry.path();
        if src == primary_src {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !crate::manifest::is_safe_relative_path(&fname) {
            continue;
        }
        let Some(kind) = classify_companion(&fname, &primary_name, &primary_stem) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(&src) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_BIOS_SIZE {
            continue;
        }
        let dest = dest_dir.join(&fname);
        if dest == src {
            continue;
        }
        match kind {
            CompanionKind::ReadOnly => {
                if let Ok(dest_meta) = std::fs::symlink_metadata(&dest) {
                    if !dest_meta.file_type().is_symlink() {
                        if cfg!(not(unix)) && meta.len() == dest_meta.len() {
                            report.linked += 1;
                        }
                        continue;
                    }
                    if let Err(e) = std::fs::remove_file(&dest) {
                        tracing::warn!("removing stale BIOS link {}: {e:#}", dest.display());
                    }
                }
                link_fn(&src, &dest)
                    .with_context(|| format!("linking PS2 BIOS companion {}", dest.display()))?;
                report.linked += 1;
                record_source_dir(&src, &mut report.source_dirs);
            }
            CompanionKind::WritableNvm => {
                if std::fs::symlink_metadata(&dest).is_ok() {
                    continue;
                }
                std::fs::copy(&src, &dest)
                    .with_context(|| format!("copying PS2 NVRAM {}", dest.display()))?;
                report.linked += 1;
            }
        }
    }
    Ok(())
}
