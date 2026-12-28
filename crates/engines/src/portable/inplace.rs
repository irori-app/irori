//! Safe, rollback-capable in-place updater for user-adopted external portable
//! emulator folders.
//!
//! Replaces binaries and bundled runtime files from a freshly verified staging
//! directory while strictly preserving existing BIOS, saves, memory cards,
//! configs, and portable user folders. Previously replaced files are backed up
//! into `.irori-update-backup.<uuid>` so any mid-update failure restores the
//! folder to its pre-update state.

use std::collections::BTreeSet;
use std::path::{Component, Path};

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;
use irori_settings_schema::AppSettings;
use serde::{Deserialize, Serialize};

use crate::manifest::is_safe_relative_path;

/// Manifest stored inside an adopted portable folder tracking only the files
/// Irori wrote during the previous update, so obsolete distribution files can
/// be pruned without ever touching user-created files.
const MANAGED_FILES_RECORD: &str = ".irori-managed-files.json";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedFilesRecord {
    #[serde(default)]
    files: Vec<String>,
}

/// Summary of an in-place external portable update.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct InPlaceUpdateReport {
    pub files_updated: usize,
    pub files_preserved: usize,
    pub files_removed: usize,
}

/// Validate that `target_dir` is a safe portable emulator folder (delegating to
/// [`irori_core_io::fs_guard::ensure_deletable`] so drive roots, `$HOME`, system
/// folders, and other launchers' folders are always rejected).
pub fn ensure_safe_portable_root(target_dir: &Path, app: &AppSettings) -> Result<()> {
    if !target_dir.is_dir() {
        bail!("{} is not an existing folder", target_dir.display());
    }
    irori_core_io::fs_guard::ensure_deletable(target_dir, app)
        .with_context(|| format!("refusing to update {}", target_dir.display()))
}

/// Normalize a relative path using forward slashes and verify every component
/// is normal.
fn normalize_rel(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => parts.push(seg.to_str()?.to_string()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether `rel` (slash-separated relative path) matches or lies beneath any
/// entry in `protected` (ASCII case-insensitive so `BIOS` and `bios` are both
/// protected across platforms).
pub fn is_protected_rel(rel: &str, protected: &[String]) -> bool {
    let rel_lower = rel.to_ascii_lowercase();
    protected.iter().any(|rule| {
        let rule_lower = rule.trim_matches('/').to_ascii_lowercase();
        if rule_lower.is_empty() {
            return false;
        }
        rel_lower == rule_lower
            || rel_lower
                .strip_prefix(&rule_lower)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Detect which protected folders/files from `candidates` currently exist
/// inside `dir` (for showing the user what will be preserved before adopting).
///
/// Matching is ASCII case-insensitive so case-sensitive filesystems (Linux)
/// still recognize `bios/` when `BIOS` sorts earlier in `candidates`, and the
/// actual on-disk entry name is returned for top-level matches.
pub fn detect_existing_protected(dir: &Path, candidates: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut top_entries: Vec<String> = std::fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    top_entries.sort();

    for rel in candidates {
        if !is_safe_relative_path(rel) {
            continue;
        }
        let key = rel.to_ascii_lowercase();
        if seen.contains(&key) {
            continue;
        }
        if !rel.contains('/') {
            if let Some(actual) = top_entries
                .iter()
                .find(|name| name.eq_ignore_ascii_case(rel))
            {
                seen.insert(key);
                found.push(actual.clone());
            }
        } else if dir.join(rel).exists() {
            seen.insert(key);
            found.push(rel.clone());
        }
    }
    found
}

/// Collect regular files under `root` as slash-separated relative paths.
/// Symlinks are skipped to avoid traversal out of staging.
fn collect_staging_files(root: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir)
            .with_context(|| format!("reading staging {}", dir.display()))?;
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .with_context(|| format!("stripping staging prefix from {}", path.display()))?;
                if let Some(norm) = normalize_rel(rel)
                    && is_safe_relative_path(&norm)
                {
                    out.push(norm);
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Update `target_dir` in-place from `staging_dir` while strictly preserving
/// every existing path matched by `protected`.
///
/// Any failure mid-update rolls back every modified or removed file from the
/// per-run backup folder.
pub fn update_in_place(
    target_dir: &Path,
    staging_dir: &Path,
    protected: &[String],
    app: &AppSettings,
) -> Result<InPlaceUpdateReport> {
    ensure_safe_portable_root(target_dir, app)?;
    if !staging_dir.is_dir() {
        bail!("staging folder {} is missing", staging_dir.display());
    }

    let staged_files = collect_staging_files(staging_dir)?;
    if staged_files.is_empty() {
        bail!("staged release contains no files");
    }

    let prev_record: ManagedFilesRecord =
        json_store::read_or_default(&target_dir.join(MANAGED_FILES_RECORD));
    let backup_dir = target_dir.join(format!(".irori-update-backup.{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&backup_dir)
        .with_context(|| format!("creating backup {}", backup_dir.display()))?;

    let mut backed_up: Vec<String> = Vec::new();
    let mut newly_created: Vec<String> = Vec::new();
    let mut next_managed: BTreeSet<String> = BTreeSet::new();
    let mut report = InPlaceUpdateReport::default();

    let apply_res = (|| -> Result<()> {
        for rel in &staged_files {
            let dst = target_dir.join(rel);
            let dst_exists = std::fs::symlink_metadata(&dst).is_ok();
            // Strictly preserve any existing file/folder covered by protected rules.
            if dst_exists && is_protected_rel(rel, protected) {
                report.files_preserved += 1;
                continue;
            }
            // Never overwrite a directory or symlink with a file if protected.
            if is_protected_rel(rel, protected)
                && dst
                    .ancestors()
                    .take_while(|a| *a != target_dir)
                    .any(|a| a.exists() && is_protected_rel(&rel_of(a, target_dir), protected))
            {
                report.files_preserved += 1;
                continue;
            }

            if dst_exists {
                let bak = backup_dir.join(rel);
                if let Some(parent) = bak.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&dst, &bak)
                    .with_context(|| format!("backing up {}", dst.display()))?;
                backed_up.push(rel.clone());
            } else {
                newly_created.push(rel.clone());
            }

            let src = staging_dir.join(rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            copy_with_permissions(&src, &dst)
                .with_context(|| format!("updating {}", dst.display()))?;
            next_managed.insert(rel.clone());
            report.files_updated += 1;
        }

        // Remove obsolete distribution files recorded by the previous Irori
        // update that are no longer in the new release and are not protected.
        for old_rel in &prev_record.files {
            if !is_safe_relative_path(old_rel)
                || next_managed.contains(old_rel)
                || is_protected_rel(old_rel, protected)
            {
                continue;
            }
            let old_path = target_dir.join(old_rel);
            if std::fs::symlink_metadata(&old_path).is_ok_and(|m| m.is_file()) {
                let bak = backup_dir.join(old_rel);
                if let Some(parent) = bak.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&old_path, &bak)
                    .with_context(|| format!("backing up obsolete {}", old_path.display()))?;
                backed_up.push(old_rel.clone());
                std::fs::remove_file(&old_path)
                    .with_context(|| format!("removing obsolete {}", old_path.display()))?;
                report.files_removed += 1;
            }
        }

        let record = ManagedFilesRecord {
            files: next_managed.into_iter().collect(),
        };
        json_store::write(&target_dir.join(MANAGED_FILES_RECORD), &record)
            .context("saving managed files record")?;
        Ok(())
    })();

    if let Err(err) = apply_res {
        rollback_in_place(target_dir, &backup_dir, &backed_up, &newly_created);
        if let Err(e) = irori_core_io::fs_guard::remove_dir_all(&backup_dir) {
            tracing::debug!("cleaning rollback backup {}: {e}", backup_dir.display());
        }
        return Err(err);
    }

    if let Err(e) = irori_core_io::fs_guard::remove_dir_all(&backup_dir) {
        tracing::warn!("cleaning in-place backup {}: {e}", backup_dir.display());
    }
    Ok(report)
}

fn rel_of(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .ok()
        .and_then(normalize_rel)
        .unwrap_or_default()
}

fn copy_with_permissions(src: &Path, dst: &Path) -> std::io::Result<()> {
    // Write to a sibling temp file then rename so partial writes cannot corrupt
    // an executable in-place.
    let tmp = dst.with_extension(format!("irori-tmp-{}", uuid::Uuid::new_v4().simple()));
    if let Err(e) = std::fs::copy(src, &tmp) {
        if let Err(rm) = std::fs::remove_file(&tmp) {
            tracing::debug!("removing temp {}: {rm}", tmp.display());
        }
        return Err(e);
    }
    if let Ok(meta) = std::fs::metadata(src)
        && let Err(e) = std::fs::set_permissions(&tmp, meta.permissions())
    {
        tracing::debug!("setting permissions on {}: {e}", tmp.display());
    }
    if let Err(e) = std::fs::rename(&tmp, dst) {
        // On Windows, `rename` fails if `dst` already exists; replace cleanly.
        if cfg!(windows) && dst.exists() {
            std::fs::remove_file(dst)?;
            if let Err(e2) = std::fs::rename(&tmp, dst) {
                if let Err(rm) = std::fs::remove_file(&tmp) {
                    tracing::debug!("removing temp {}: {rm}", tmp.display());
                }
                return Err(e2);
            }
        } else {
            if let Err(rm) = std::fs::remove_file(&tmp) {
                tracing::debug!("removing temp {}: {rm}", tmp.display());
            }
            return Err(e);
        }
    }
    Ok(())
}

fn rollback_in_place(
    target_dir: &Path,
    backup_dir: &Path,
    backed_up: &[String],
    newly_created: &[String],
) {
    for rel in newly_created {
        let p = target_dir.join(rel);
        if let Err(e) = std::fs::remove_file(&p)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("rollback removing {}: {e}", p.display());
        }
    }
    for rel in backed_up {
        let bak = backup_dir.join(rel);
        let dst = target_dir.join(rel);
        if bak.is_file() {
            if let Some(parent) = dst.parent()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                tracing::debug!("creating rollback parent {}: {e}", parent.display());
            }
            if let Err(e) = copy_with_permissions(&bak, &dst) {
                tracing::warn!("rollback restoring {}: {e}", dst.display());
            }
        }
    }
}
