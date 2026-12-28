//! Linked folders (external symlinks inside a Wine/Proton prefix) scanning
//! and post-restore opt-in symlink recreation.

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard;
use serde::{Deserialize, Serialize};

use super::create::validate_resolved_prefix_path;

const MAX_SCAN_DEPTH: usize = 12;
const MAX_SCAN_ENTRIES: usize = 50_000;

/// Serializable record of one user-created external symlink inside a prefix,
/// stored in `prefix-backup.json` so backups record linked folders by path and
/// target without copying their host payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSymlinkEntry {
    /// Forward-slash relative path inside the prefix (e.g. `drive_c/Games/Mods`).
    pub rel_path: String,
    /// Original symlink target path on the host.
    pub target: String,
}

/// Live status of one external symlink found inside a prefix on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedFolderInfo {
    /// Forward-slash relative path inside the prefix.
    pub rel_path: String,
    /// Full path to the symlink itself on disk.
    pub abs_link: PathBuf,
    /// Target path recorded by the symlink.
    pub target: PathBuf,
    /// `true` when the target does not currently exist or is unmounted.
    pub broken: bool,
}

/// Normalize and validate a relative path inside a prefix (non-empty, relative,
/// no `..` traversal, no Windows prefix/root components).
pub fn normalize_rel_inside_prefix(rel_inside: &str) -> Result<PathBuf> {
    let trimmed = rel_inside.trim().replace('\\', "/");
    if trimmed.starts_with('/') {
        bail!("Path inside prefix must be relative: {rel_inside}");
    }
    let stripped = trimmed.trim_start_matches("./").trim_end_matches('/');
    if stripped.is_empty() {
        bail!("Enter a folder path inside the prefix.");
    }
    let mut out = PathBuf::new();
    for comp in Path::new(stripped).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir => {
                bail!("Path inside prefix cannot contain parent traversal (..): {rel_inside}");
            }
            Component::RootDir | Component::Prefix(_) => {
                bail!("Path inside prefix must be relative: {rel_inside}");
            }
        }
    }
    if out.as_os_str().is_empty() {
        bail!("Enter a folder path inside the prefix.");
    }
    Ok(out)
}

fn rel_to_slash_string(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Returns `true` for standard Wine-managed symlinks (`dosdevices/*`, umu's
/// `pfx` self-link, and default `drive_c/users/<user>/{Desktop,Documents,...}`
/// XDG links) that should not be presented as user-created linked folders.
fn is_wine_managed_symlink(rel: &Path) -> bool {
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    if parts.as_slice() == ["pfx"] {
        return true;
    }
    let tail = if parts.first().map(String::as_str) == Some("pfx") {
        parts.get(1..).unwrap_or(&[])
    } else {
        parts.as_slice()
    };
    if tail.first().map(String::as_str) == Some("dosdevices") {
        return true;
    }
    // `drive_c/users/<user>/<shell_folder>`
    if tail.len() == 4
        && tail.first().map(String::as_str) == Some("drive_c")
        && tail.get(1).map(String::as_str) == Some("users")
    {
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
        if let Some(leaf) = tail.get(3).map(String::as_str)
            && SHELL_DIRS.contains(&leaf)
        {
            return true;
        }
    }
    false
}

/// Resolve `link_target` relative to `link_parent` lexically (without requiring
/// the target to exist) to test whether it points outside `canon_prefix`.
fn resolve_link_target(link_parent: &Path, link_target: &Path) -> PathBuf {
    let joined = if link_target.is_absolute() {
        link_target.to_path_buf()
    } else {
        link_parent.join(link_target)
    };
    let mut normalized = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn points_outside_prefix(canon_prefix: &Path, link_abs: &Path, link_target: &Path) -> bool {
    let parent = link_abs.parent().unwrap_or(canon_prefix);
    let resolved = if let Ok(canon_target) = fs::canonicalize(link_abs) {
        canon_target
    } else {
        resolve_link_target(parent, link_target)
    };
    !resolved.starts_with(canon_prefix)
}

/// Scan `prefix` for user-created symlinks pointing outside `prefix` without
/// following symlinks. Wine's own `dosdevices/*` and standard user shell folder
/// links are filtered out.
pub fn scan_external_symlinks(prefix: &Path) -> Vec<LinkedFolderInfo> {
    if !prefix.is_dir() {
        return Vec::new();
    }
    let canon_prefix = fs::canonicalize(prefix).unwrap_or_else(|_| prefix.to_path_buf());
    let mut found = Vec::new();
    let mut stack = vec![(PathBuf::new(), 0usize)];
    let mut seen = 0usize;

    while let Some((rel_dir, depth)) = stack.pop() {
        if depth > MAX_SCAN_DEPTH || seen >= MAX_SCAN_ENTRIES {
            continue;
        }
        let abs_dir = if rel_dir.as_os_str().is_empty() {
            canon_prefix.clone()
        } else {
            canon_prefix.join(&rel_dir)
        };
        let Ok(entries) = fs::read_dir(&abs_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_SCAN_ENTRIES {
                break;
            }
            let rel = if rel_dir.as_os_str().is_empty() {
                PathBuf::from(entry.file_name())
            } else {
                rel_dir.join(entry.file_name())
            };
            let abs = entry.path();
            let Ok(meta) = fs::symlink_metadata(&abs) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                if is_wine_managed_symlink(&rel) {
                    continue;
                }
                let Ok(raw_target) = fs::read_link(&abs) else {
                    continue;
                };
                if points_outside_prefix(&canon_prefix, &abs, &raw_target) {
                    let target_display = if raw_target.is_absolute() {
                        raw_target.clone()
                    } else {
                        resolve_link_target(abs.parent().unwrap_or(&canon_prefix), &raw_target)
                    };
                    let broken = fs::metadata(&abs).is_err();
                    found.push(LinkedFolderInfo {
                        rel_path: rel_to_slash_string(&rel),
                        abs_link: prefix.join(&rel),
                        target: target_display,
                        broken,
                    });
                }
            } else if meta.is_dir() {
                // Skip Wine's dosdevices directory entirely.
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name == "dosdevices" {
                    continue;
                }
                stack.push((rel, depth + 1));
            }
        }
    }

    found.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    found
}

/// Remap an archived external symlink target when `origin_home` differs from
/// `current_home` and the original path does not exist locally.
pub fn resolve_restore_link_target(
    raw_target: &str,
    origin_home: Option<&str>,
    current_home: Option<&Path>,
) -> PathBuf {
    let orig = PathBuf::from(raw_target);
    if orig.exists() {
        return orig;
    }
    if let (Some(oh), Some(ch)) = (origin_home, current_home) {
        let oh_trimmed = oh.trim_end_matches(['/', '\\']);
        if !oh_trimmed.is_empty()
            && let Some(rest) = raw_target
                .strip_prefix(oh_trimmed)
                .and_then(|r| r.strip_prefix('/').or_else(|| r.strip_prefix('\\')))
            && !Path::new(rest).components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return ch.join(rest);
        }
    }
    orig
}

/// Recreate ONLY the external symlinks the user explicitly opted into after an
/// atomic prefix restore. Never modifies host target folders.
pub fn recreate_external_symlinks(
    prefix: &Path,
    entries: &[ExternalSymlinkEntry],
    selected_rel_paths: &[String],
    origin_home: Option<&str>,
    current_home: Option<&Path>,
) -> Vec<(String, Result<LinkedFolderInfo>)> {
    let mut results = Vec::new();
    for entry in entries {
        if !selected_rel_paths.iter().any(|s| s == &entry.rel_path) {
            continue;
        }
        let target = resolve_restore_link_target(&entry.target, origin_home, current_home);
        let outcome = create_opt_in_symlink(prefix, &entry.rel_path, &target);
        results.push((entry.rel_path.clone(), outcome));
    }
    results
}

fn create_opt_in_symlink(
    prefix: &Path,
    rel_inside: &str,
    target: &Path,
) -> Result<LinkedFolderInfo> {
    validate_resolved_prefix_path(prefix)?;
    let rel = normalize_rel_inside_prefix(rel_inside)?;
    if !target.is_absolute()
        || target.to_string_lossy().contains('\0')
        || target
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        bail!(
            "External link target must be a clean absolute path: {}",
            target.display()
        );
    }
    archive_guard::ensure_no_symlinks(prefix, &rel)?;
    let link_abs = prefix.join(&rel);
    if fs::symlink_metadata(&link_abs).is_ok() {
        bail!(
            "Cannot recreate link {}: path already exists",
            rel_to_slash_string(&rel)
        );
    }
    if let Some(parent) = link_abs.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, &link_abs)
        .with_context(|| format!("linking {} -> {}", link_abs.display(), target.display()))?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(target, &link_abs)
        .with_context(|| format!("linking {} -> {}", link_abs.display(), target.display()))?;

    let broken = fs::metadata(&link_abs).is_err();
    Ok(LinkedFolderInfo {
        rel_path: rel_to_slash_string(&rel),
        abs_link: link_abs,
        target: target.to_path_buf(),
        broken,
    })
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
