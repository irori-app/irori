//! 7-Zip archive extraction with expansion-ratio caps, `archive_guard`
//! validation, cancellable bounded writes, and executable detection for Unix.

use std::fs::File;
#[cfg(any(unix, test))]
use std::io::{self, Read as _};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard;
use tokio_util::sync::CancellationToken;

use super::{
    ExtractLimits, ExtractOptions, ExtractOutcome, UnsafePathPolicy, copy_bounded,
    remove_symlink_at, transform_rel_path, validate_normalized_entry,
};

pub(super) fn extract_7z(
    archive: &Path,
    dest: &Path,
    opts: ExtractOptions<'_>,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    let archive_bytes = std::fs::metadata(archive).map_or(0, |m| m.len());
    let max_bytes = opts
        .limits
        .effective_max_bytes(Some(archive_bytes))
        .or_else(|| ExtractLimits::seven_zip_default(archive_bytes).max_bytes);

    let mut reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
        .map_err(|e| anyhow::anyhow!("the 7-Zip archive could not be opened: {e}"))?;
    let mut entry_count = 0usize;
    let mut total_written = 0u64;
    let mut failure: Option<anyhow::Error> = None;
    let mut cancelled = false;

    let result = reader.for_each_entries(|entry, data| {
        if cancel.is_cancelled() {
            cancelled = true;
            return Ok(false);
        }
        let clean_rel = match validate_normalized_entry(entry.name()) {
            Ok(Some(rel)) => rel,
            Ok(None) => return Ok(true),
            Err(e) => match opts.unsafe_paths {
                UnsafePathPolicy::Fail => {
                    failure = Some(e);
                    return Ok(false);
                }
                UnsafePathPolicy::SkipAndWarn => {
                    tracing::warn!("skipped unsafe 7-Zip entry {}", entry.name());
                    return Ok(true);
                }
            },
        };
        let Some(rel) = transform_rel_path(clean_rel, &opts) else {
            return Ok(true);
        };

        let out = dest.join(&rel);
        if !out.starts_with(dest) {
            failure = Some(anyhow::anyhow!(
                "the 7-Zip archive holds an unsafe path: {}",
                entry.name()
            ));
            return Ok(false);
        }

        let outcome = if entry.is_directory() {
            archive_guard::ensure_no_symlinks(dest, &rel).and_then(|()| {
                std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))
            })
        } else {
            entry_count += 1;
            if let Some(limit) = opts.limits.max_entries
                && entry_count > limit
            {
                failure = Some(anyhow::anyhow!(
                    "the 7-Zip archive contains more than {limit} files"
                ));
                return Ok(false);
            }
            (|| -> Result<()> {
                let parent = rel.parent().unwrap_or(Path::new(""));
                archive_guard::ensure_no_symlinks(dest, parent)?;
                std::fs::create_dir_all(dest.join(parent))
                    .with_context(|| format!("creating {}", dest.join(parent).display()))?;
                remove_symlink_at(&out)?;
                let mut f =
                    File::create(&out).with_context(|| format!("writing {}", out.display()))?;
                let res = copy_bounded(data, &mut f, cancel, &mut total_written, max_bytes, |_| {})
                    .with_context(|| format!("unpacking {}", out.display()))?;
                if res.is_cancelled() {
                    cancelled = true;
                }
                Ok(())
            })()
        };

        if cancelled {
            return Ok(false);
        }
        match outcome {
            Ok(()) => Ok(true),
            Err(e) => {
                failure = Some(e);
                Ok(false)
            }
        }
    });

    if cancelled {
        return Ok(ExtractOutcome::Cancelled);
    }
    if let Some(e) = failure {
        return Err(e);
    }
    if let Err(e) = result {
        if cancel.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        bail!("the 7-Zip archive could not be unpacked: {e}");
    }
    if opts.mark_7z_executables {
        mark_programs_executable(dest);
    }
    Ok(ExtractOutcome::Done)
}

/// Whether `lower_name` is a shared library (`.so`, `.so.*`, `.dylib`) or Java
/// bytecode (`.class`, which shares Mach-O's `0xCAFEBABE` magic) that must not
/// receive `+x`.
#[cfg(any(unix, test))]
fn is_non_executable_artifact(lower_name: &str) -> bool {
    lower_name.ends_with(".so")
        || lower_name.contains(".so.")
        || lower_name.ends_with(".dylib")
        || lower_name.ends_with(".class")
}

/// Whether `path` is a genuine Unix/macOS runnable program (`.AppImage`, `.sh`,
/// ELF binary, Mach-O binary, or `#!` script) and not a shared library.
#[cfg(any(unix, test))]
pub(crate) fn should_mark_executable(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if is_non_executable_artifact(&lower) {
        return false;
    }
    if lower.ends_with(".appimage") || lower.ends_with(".sh") {
        return true;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    let mut filled = 0;
    while filled < magic.len() {
        let Some(slot) = magic.get_mut(filled..) else {
            break;
        };
        match file.read(slot) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
    let Some(head) = magic.get(..filled) else {
        return false;
    };
    if head.starts_with(b"\x7fELF") || head.starts_with(b"#!") {
        return true;
    }
    if let Ok(four) = <[u8; 4]>::try_from(head) {
        return matches!(
            u32::from_be_bytes(four),
            0xFEED_FACE
                | 0xCEFA_EDFE
                | 0xFEED_FACF
                | 0xCFFA_EDFE
                | 0xCAFE_BABE
                | 0xBEBA_FECA
                | 0xCAFE_BABF
                | 0xBFBA_FECA
        );
    }
    false
}

/// Scan up to four folders deep and apply `+x` on Unix to genuine runnable
/// binaries and scripts, skipping shared libraries and symlinks.
pub fn mark_programs_executable(dir: &Path) {
    #[cfg(unix)]
    {
        fn walk(dir: &Path, depth: usize) {
            use std::os::unix::fs::PermissionsExt as _;
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if kind.is_dir() {
                    if depth > 0 {
                        walk(&path, depth - 1);
                    }
                } else if kind.is_file()
                    && should_mark_executable(&path)
                    && let Ok(meta) = std::fs::metadata(&path)
                {
                    let mut perms = meta.permissions();
                    perms.set_mode(perms.mode() | 0o755);
                    let _ = std::fs::set_permissions(&path, perms);
                }
            }
        }
        walk(dir, 4);
    }
    #[cfg(not(unix))]
    let _ = dir;
}
