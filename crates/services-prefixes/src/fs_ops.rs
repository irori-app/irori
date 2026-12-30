//! Symlink-safe prefix cloning and non-following prefix disk usage measurement.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core_io::fs_guard;
use irori_runtime::prefix::validate_resolved_prefix_path;

static CLONE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Clone a Wine/Proton prefix directory from `src` to `dest` safely without
/// dereferencing symlinks (preserving internal and external symlinks as links).
/// Copies into a sibling staging folder first and atomically renames into `dest`.
pub(crate) fn clone_prefix_dir(src: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    validate_resolved_prefix_path(src)?;
    validate_resolved_prefix_path(dest)?;
    if !src.is_dir() {
        bail!("Source prefix not found: {}", src.display());
    }
    if fs::symlink_metadata(dest).is_ok() {
        bail!("Destination prefix already exists: {}", dest.display());
    }
    let canon_src = fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    let pre_canon_dest = canonicalize_with_nonexistent_tail(dest);
    if pre_canon_dest.starts_with(&canon_src) || canon_src.starts_with(&pre_canon_dest) {
        bail!("Destination prefix cannot be inside or overlap the source prefix.");
    }
    let parent = dest
        .parent()
        .context("Destination prefix has no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let canon_parent = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    let file_name = dest
        .file_name()
        .context("Destination prefix has no folder name")?;
    let canon_dest = canon_parent.join(file_name);
    if canon_dest.starts_with(&canon_src) || canon_src.starts_with(&canon_dest) {
        bail!("Destination prefix cannot be inside or overlap the source prefix.");
    }

    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "prefix".to_string());
    let seq = CLONE_SEQ.fetch_add(1, Ordering::Relaxed);
    let staging = dest.with_file_name(format!(".{name}.irori-clone-{}-{seq}", std::process::id()));
    if fs::symlink_metadata(&staging).is_ok() {
        fs_guard::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;

    let copy_res = copy_tree_no_follow(src, &staging, cancel);
    match copy_res {
        Ok(()) => {
            if let Err(err) = fs::rename(&staging, dest) {
                if let Err(rm_err) = fs_guard::remove_dir_all(&staging) {
                    tracing::warn!("cleaning staging clone {}: {rm_err:#}", staging.display());
                }
                return Err(err)
                    .with_context(|| format!("placing cloned prefix {}", dest.display()));
            }
            Ok(())
        }
        Err(err) => {
            if let Err(rm_err) = fs_guard::remove_dir_all(&staging) {
                tracing::warn!("cleaning staging clone {}: {rm_err:#}", staging.display());
            }
            Err(err)
        }
    }
}

fn copy_tree_no_follow(src: &Path, dst: &Path, cancel: &CancellationToken) -> Result<()> {
    let mut stack = vec![PathBuf::new()];
    while let Some(rel_dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(irori_runtime::Cancelled.into());
        }
        let src_dir = if rel_dir.as_os_str().is_empty() {
            src.to_path_buf()
        } else {
            src.join(&rel_dir)
        };
        let dst_dir = if rel_dir.as_os_str().is_empty() {
            dst.to_path_buf()
        } else {
            dst.join(&rel_dir)
        };
        let entries =
            fs::read_dir(&src_dir).with_context(|| format!("reading {}", src_dir.display()))?;
        for entry in entries.flatten() {
            if cancel.is_cancelled() {
                return Err(irori_runtime::Cancelled.into());
            }
            let file_name = entry.file_name();
            let src_path = entry.path();
            let dst_path = dst_dir.join(&file_name);
            let meta = match fs::symlink_metadata(&src_path) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!("skipping unreadable {}: {e}", src_path.display());
                    continue;
                }
            };
            if meta.file_type().is_symlink() {
                let target = fs::read_link(&src_path)
                    .with_context(|| format!("reading symlink {}", src_path.display()))?;
                #[cfg(unix)]
                std::os::unix::fs::symlink(&target, &dst_path).with_context(|| {
                    format!(
                        "cloning symlink {} -> {}",
                        dst_path.display(),
                        target.display()
                    )
                })?;
                #[cfg(windows)]
                {
                    let is_dir = fs::metadata(&src_path).is_ok_and(|m| m.is_dir());
                    let res = if is_dir {
                        std::os::windows::fs::symlink_dir(&target, &dst_path)
                    } else {
                        std::os::windows::fs::symlink_file(&target, &dst_path)
                    };
                    res.with_context(|| {
                        format!(
                            "cloning symlink {} -> {}",
                            dst_path.display(),
                            target.display()
                        )
                    })?;
                }
            } else if meta.is_dir() {
                fs::create_dir_all(&dst_path)
                    .with_context(|| format!("creating {}", dst_path.display()))?;
                let next_rel = if rel_dir.as_os_str().is_empty() {
                    PathBuf::from(file_name)
                } else {
                    rel_dir.join(file_name)
                };
                stack.push(next_rel);
            } else if meta.is_file() {
                fs::copy(&src_path, &dst_path).with_context(|| {
                    format!("copying {} to {}", src_path.display(), dst_path.display())
                })?;
                #[cfg(unix)]
                if let Err(e) = fs::set_permissions(&dst_path, meta.permissions())
                    && e.kind() != std::io::ErrorKind::PermissionDenied
                {
                    tracing::debug!("preserving permissions on {}: {e}", dst_path.display());
                }
            }
        }
    }
    Ok(())
}

/// Measure disk usage of `prefix` in bytes without following symlinks.
pub(crate) fn measure_prefix_disk_bytes(prefix: &Path) -> u64 {
    if !prefix.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![prefix.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Canonicalize the deepest existing ancestor of `path` and append the remaining
/// non-existent tail components so symlinked destination subpaths are detected
/// before creating directories or staging trees.
fn canonicalize_with_nonexistent_tail(path: &Path) -> PathBuf {
    let mut tail: Vec<&std::ffi::OsStr> = Vec::new();
    let mut cur = path;
    loop {
        if let Ok(canon) = fs::canonicalize(cur) {
            let mut out = canon;
            for seg in tail.into_iter().rev() {
                out.push(seg);
            }
            return out;
        }
        let Some(name) = cur.file_name() else {
            return path.to_path_buf();
        };
        tail.push(name);
        let Some(parent) = cur.parent() else {
            return path.to_path_buf();
        };
        cur = parent;
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;

    #[cfg(unix)]
    #[test]
    fn clone_prefix_preserves_symlinks_without_copying_external_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src-pfx");
        let dst = dir.path().join("dst-pfx");
        let ext = dir.path().join("external-data");
        std::fs::create_dir_all(src.join("drive_c")).unwrap();
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(src.join("system.reg"), "#arch=win64\n").unwrap();
        std::fs::write(ext.join("huge.bin"), vec![42u8; 4096]).unwrap();
        std::os::unix::fs::symlink(&ext, src.join("drive_c/Linked")).unwrap();

        clone_prefix_dir(&src, &dst, &CancellationToken::new()).unwrap();
        assert!(dst.join("system.reg").is_file());
        let link_meta = std::fs::symlink_metadata(dst.join("drive_c/Linked")).unwrap();
        assert!(link_meta.file_type().is_symlink());
        assert_eq!(std::fs::read_link(dst.join("drive_c/Linked")).unwrap(), ext);
        assert!(measure_prefix_disk_bytes(&dst) < 1024);
    }

    #[cfg(unix)]
    #[test]
    fn clone_rejects_symlink_parent_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("pfx-sec");
        std::fs::create_dir_all(prefix.join("drive_c")).unwrap();

        let alias_parent = dir.path().join("alias-to-src");
        std::os::unix::fs::symlink(&prefix, &alias_parent).unwrap();
        let overlapping_dest = alias_parent.join("nested-clone");
        assert!(clone_prefix_dir(&prefix, &overlapping_dest, &CancellationToken::new()).is_err());
        assert!(!prefix.join("nested-clone").exists());
    }
}
