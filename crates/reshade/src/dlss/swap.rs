//! Journaled DLSS / NGX DLL swap, content-addressed original-file backup,
//! 1-click enable/disable toggle, and atomic restore.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core_io::archive_guard::{ensure_no_symlinks, relative_entry_path};

use super::library::library_blob_path;
use super::{BackupRecord, DlssSlotSelection, classify_ngx_dll_name};
use crate::journal::{
    self, DISABLED_SUFFIX, FileRecord, Manifest, RemoveReport, sha256_file_with_size,
};
use crate::layer::GraphicsMod;
use crate::pe::{self, Machine};
use crate::{Api, ReshadeError};

/// Path of a content-addressed original-DLL backup blob inside `backups_dir`.
pub(crate) fn backup_blob_path(backups_dir: &Path, orig_sha256: &str) -> Result<PathBuf> {
    if orig_sha256.len() != 64
        || !orig_sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        bail!("Invalid backup SHA-256 digest");
    }
    Ok(backups_dir.join(format!("{orig_sha256}.bin")))
}

fn disabled_path_for(dir: &Path, rel: &Path) -> PathBuf {
    let target = dir.join(rel);
    let name = rel.file_name().unwrap_or_default().to_string_lossy();
    target.with_file_name(format!("{name}{DISABLED_SUFFIX}"))
}

fn ensure_verified_backup(
    backups_dir: &Path,
    src: &Path,
    orig_sha256: &str,
    orig_size: u64,
) -> Result<PathBuf> {
    let blob = backup_blob_path(backups_dir, orig_sha256)?;
    let already_ok = blob.is_file()
        && sha256_file_with_size(&blob).is_ok_and(|(h, sz)| h == orig_sha256 && sz == orig_size);
    if !already_ok {
        std::fs::create_dir_all(backups_dir)
            .with_context(|| format!("Could not create {}", backups_dir.display()))?;
        journal::copy_file_atomic_pub(src, &blob)?;
        let (written_sha, written_size) = sha256_file_with_size(&blob)?;
        if written_sha != orig_sha256 || written_size != orig_size {
            if let Err(e) = std::fs::remove_file(&blob) {
                tracing::warn!("cleaning corrupt DLSS backup {}: {e}", blob.display());
            }
            bail!("Original DLL changed while creating backup");
        }
    }
    Ok(blob)
}

fn restore_from_backup(backups_dir: &Path, backup: &BackupRecord, dest: &Path) -> Result<()> {
    let blob = backup_blob_path(backups_dir, &backup.orig_sha256)?;
    if !blob.is_file() {
        bail!(
            "Backup for {} is missing from {}",
            backup.path.display(),
            backups_dir.display()
        );
    }
    let (blob_sha, blob_size) = sha256_file_with_size(&blob)?;
    if blob_sha != backup.orig_sha256 || blob_size != backup.orig_size {
        bail!(
            "Backup checksum mismatch for {}; refusing to restore corrupt file",
            backup.path.display()
        );
    }
    journal::copy_file_atomic_pub(&blob, dest)
}

fn file_matches(path: &Path, expected_sha: &str, expected_size: u64) -> bool {
    std::fs::symlink_metadata(path)
        .ok()
        .is_some_and(|m| m.is_file() && m.len() == expected_size)
        && sha256_file_with_size(path).is_ok_and(|(h, _)| h == expected_sha)
}

/// Parameters for [`swap_in_game`].
pub struct DlssSwapRequest<'a> {
    pub game_root: &'a Path,
    pub exe: &'a Path,
    pub journal_path: &'a Path,
    pub library_dir: &'a Path,
    pub backups_dir: &'a Path,
    pub journals_root: &'a Path,
    pub selections: &'a [DlssSlotSelection],
    pub cancel: &'a CancellationToken,
}

type PlannedSlot = (PathBuf, PathBuf, FileRecord, Option<BackupRecord>);

fn plan_dlss_selections(
    game_root: &Path,
    library_dir: &Path,
    backups_dir: &Path,
    previous: Option<&Manifest>,
    selections: &[DlssSlotSelection],
) -> Result<(Vec<PlannedSlot>, HashSet<PathBuf>)> {
    let mut planned: Vec<PlannedSlot> = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    for sel in selections {
        let rel = relative_entry_path(&sel.rel_path)
            .with_context(|| format!("unsafe path {}", sel.rel_path.display()))?;
        if !seen_paths.insert(rel.clone()) {
            bail!("Duplicate DLSS target slot {}", rel.display());
        }
        let raw_name = rel
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(ReshadeError::NotNgxDll)?;
        if classify_ngx_dll_name(raw_name).is_none() {
            bail!(ReshadeError::NotNgxDll);
        }
        ensure_no_symlinks(game_root, &rel)?;

        let blob = library_blob_path(library_dir, &sel.library_id)?;
        if !blob.is_file() {
            bail!("Selected DLSS library file is missing");
        }
        let (blob_sha, blob_size) = sha256_file_with_size(&blob)?;
        if blob_sha != sel.library_id {
            bail!("Selected DLSS library file failed checksum verification");
        }
        let pe_info = pe::read_file(&blob).map_err(|_| ReshadeError::NotNgxDll)?;
        if !pe_info.is_dll || pe_info.machine != Machine::X64 {
            bail!(ReshadeError::NgxArch);
        }

        let target = game_root.join(&rel);
        let prev_file = previous.and_then(|m| m.files.iter().find(|f| f.path == rel));
        let prev_backup = previous.and_then(|m| m.backups.iter().find(|b| b.path == rel));

        let backup = if journal::exists(&target) {
            let (disk_sha, disk_size) = sha256_file_with_size(&target)?;
            let matches_prev_swap =
                prev_file.is_some_and(|f| f.sha256 == disk_sha && f.size == disk_size);
            let matches_prev_orig =
                prev_backup.is_some_and(|b| b.orig_sha256 == disk_sha && b.orig_size == disk_size);
            if let Some(existing_backup) = prev_backup
                && (matches_prev_swap || matches_prev_orig)
            {
                backup_blob_path(backups_dir, &existing_backup.orig_sha256)?;
                Some(existing_backup.clone())
            } else if prev_backup.is_none() && matches_prev_swap {
                None
            } else {
                ensure_verified_backup(backups_dir, &target, &disk_sha, disk_size)?;
                let orig_version = pe::read_file_version(&target).map(|v| v.to_string());
                Some(BackupRecord {
                    path: rel.clone(),
                    orig_sha256: disk_sha,
                    orig_size: disk_size,
                    orig_version,
                })
            }
        } else {
            None
        };

        planned.push((
            rel.clone(),
            blob,
            FileRecord {
                path: rel,
                sha256: blob_sha,
                size: blob_size,
            },
            backup,
        ));
    }
    Ok((planned, seen_paths))
}

fn cleanup_omitted_slots(
    game_root: &Path,
    backups_dir: &Path,
    prev: &Manifest,
    seen_paths: &HashSet<PathBuf>,
) {
    for old in &prev.files {
        if seen_paths.contains(&old.path) {
            continue;
        }
        let old_backup = prev.backups.iter().find(|b| b.path == old.path);
        let target = game_root.join(&old.path);
        let disabled = disabled_path_for(game_root, &old.path);
        if let Some(b) = old_backup {
            if prev.enabled
                && file_matches(&target, &old.sha256, old.size)
                && let Err(e) = restore_from_backup(backups_dir, b, &target)
            {
                tracing::warn!("restoring deselected DLSS slot {}: {e:#}", target.display());
            }
        } else if file_matches(&target, &old.sha256, old.size) {
            if let Err(e) = std::fs::remove_file(&target) {
                tracing::warn!("removing deselected DLSS file {}: {e}", target.display());
            }
        } else if file_matches(&disabled, &old.sha256, old.size)
            && let Err(e) = std::fs::remove_file(&disabled)
        {
            tracing::warn!(
                "removing deselected disabled DLSS file {}: {e}",
                disabled.display()
            );
        }
    }
}

/// Apply `selections` to `game_root`, backing up any original game DLLs
/// atomically before writing, preserving original backups across multi-version
/// swaps, and rolling back completely on error or cancellation. Blocking.
pub fn swap_in_game(
    req: DlssSwapRequest<'_>,
    guard: &dyn Fn(&Path) -> Result<()>,
) -> Result<Option<Manifest>> {
    let previous = journal::load(req.journal_path)?;
    if req.selections.is_empty() {
        if let Some(prev) = previous {
            remove_dlss(
                req.journal_path,
                req.backups_dir,
                req.journals_root,
                &prev,
                guard,
            )?;
        }
        return Ok(None);
    }
    let game_root = std::fs::canonicalize(req.game_root)
        .with_context(|| format!("{} does not exist", req.game_root.display()))?;
    if !game_root.is_dir() {
        bail!("{} does not exist", game_root.display());
    }

    let (planned, seen_paths) = plan_dlss_selections(
        &game_root,
        req.library_dir,
        req.backups_dir,
        previous.as_ref(),
        req.selections,
    )?;

    let mut created_dirs = previous
        .as_ref()
        .map(|m| m.created_dirs.clone())
        .unwrap_or_default();
    for (rel, _, _, _) in &planned {
        let mut acc = PathBuf::new();
        if let Some(parent) = rel.parent() {
            for part in parent.components() {
                acc.push(part);
                if !journal::exists(&game_root.join(&acc)) && !created_dirs.contains(&acc) {
                    created_dirs.push(acc.clone());
                }
            }
        }
    }

    let primary_dll = planned
        .first()
        .map(|(rel, _, _, _)| rel.to_string_lossy().into_owned())
        .unwrap_or_else(|| "nvngx_dlss.dll".to_string());
    let records: Vec<FileRecord> = planned.iter().map(|(_, _, rec, _)| rec.clone()).collect();
    let backups: Vec<BackupRecord> = planned
        .iter()
        .filter_map(|(_, _, _, b)| b.clone())
        .collect();

    let mut next = Manifest {
        kind: GraphicsMod::Dlss,
        version: "local".to_string(),
        exe: req.exe.to_path_buf(),
        machine: Machine::X64,
        api: Api::Dxgi,
        dll: primary_dll,
        dir: game_root.clone(),
        enabled: true,
        complete: false,
        overrides: Vec::new(),
        files: records,
        created_dirs: created_dirs.clone(),
        addon: false,
        source: None,
        optiscaler: None,
        backups,
    };

    journal::save_manifest(req.journal_path, &next)?;

    let mut applied_rels: Vec<(PathBuf, Option<BackupRecord>)> = Vec::new();
    let write_res = (|| -> Result<()> {
        for rel in &created_dirs {
            let full = game_root.join(rel);
            if !journal::exists(&full) {
                std::fs::create_dir(&full)
                    .with_context(|| format!("Could not create {}", full.display()))?;
            }
        }
        for (rel, blob, rec, backup) in &planned {
            if req.cancel.is_cancelled() {
                bail!(irori_runtime::Cancelled);
            }
            let target = game_root.join(rel);
            let disabled = disabled_path_for(&game_root, rel);
            if !file_matches(&target, &rec.sha256, rec.size) {
                journal::copy_file_atomic_pub(blob, &target)?;
                applied_rels.push((rel.clone(), backup.clone()));
            }
            if journal::exists(&disabled)
                && let Err(e) = std::fs::remove_file(&disabled)
            {
                tracing::debug!("removing stale disabled DLSS {}: {e}", disabled.display());
            }
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        for (rel, backup) in applied_rels.into_iter().rev() {
            let target = game_root.join(&rel);
            if let Some(b) = backup {
                if let Err(rb) = restore_from_backup(req.backups_dir, &b, &target) {
                    tracing::warn!("rolling back {}: {rb:#}", target.display());
                }
            } else if let Err(e) = std::fs::remove_file(&target) {
                tracing::warn!("rolling back added file {}: {e}", target.display());
            }
        }
        if let Some(prev) = &previous {
            if let Err(e) = journal::save_manifest(req.journal_path, prev) {
                tracing::warn!("restoring previous DLSS manifest: {e:#}");
            }
        } else if let Err(e) = std::fs::remove_file(req.journal_path) {
            tracing::debug!("removing rolled-back DLSS manifest: {e}");
        }
        return Err(err);
    }

    if let Some(prev) = &previous {
        cleanup_omitted_slots(&game_root, req.backups_dir, prev, &seen_paths);
    }

    next.complete = true;
    journal::save_manifest(req.journal_path, &next)?;
    prune_unreferenced_backups(req.backups_dir, req.journals_root);
    Ok(Some(next))
}

/// Toggle all DLSS / NGX slots in `manifest` on or off.
/// - Disabling atomically restores original game DLLs from verified backups
///   and renames added-only DLLs with `.irori-disabled`.
/// - Enabling reapplies library DLLs (backing up first if a game update changed
///   the original on disk) and renames `.irori-disabled` slots back.
///
/// Returns paths that were skipped because a game update modified them on disk.
/// Blocking.
pub fn set_dlss_enabled(
    journal_path: &Path,
    library_dir: &Path,
    backups_dir: &Path,
    manifest: &mut Manifest,
    enabled: bool,
) -> Result<Vec<PathBuf>> {
    manifest.checked()?;
    if manifest.enabled == enabled {
        return Ok(Vec::new());
    }
    let dir = manifest.dir.clone();
    let mut skipped = Vec::new();
    let mut updated_backups = manifest.backups.clone();

    if !enabled {
        for rec in &manifest.files {
            ensure_no_symlinks(&dir, &rec.path)?;
            let target = dir.join(&rec.path);
            if let Some(b) = manifest.backups.iter().find(|b| b.path == rec.path) {
                if file_matches(&target, &rec.sha256, rec.size) {
                    restore_from_backup(backups_dir, b, &target)?;
                } else if !file_matches(&target, &b.orig_sha256, b.orig_size) {
                    skipped.push(rec.path.clone());
                }
            } else if file_matches(&target, &rec.sha256, rec.size) {
                let disabled = disabled_path_for(&dir, &rec.path);
                if journal::exists(&disabled) {
                    bail!(ReshadeError::DllTaken {
                        name: disabled
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    });
                }
                std::fs::rename(&target, &disabled)
                    .with_context(|| format!("Could not rename {}", target.display()))?;
            } else {
                skipped.push(rec.path.clone());
            }
        }
    } else {
        for rec in &manifest.files {
            ensure_no_symlinks(&dir, &rec.path)?;
            let target = dir.join(&rec.path);
            let blob = library_blob_path(library_dir, &rec.sha256)?;
            if !file_matches(&blob, &rec.sha256, rec.size) {
                bail!(
                    "Imported DLSS file for {} is missing from the local library",
                    rec.path.display()
                );
            }
            if let Some(b_idx) = updated_backups.iter().position(|b| b.path == rec.path) {
                let b = &updated_backups[b_idx];
                if journal::exists(&target)
                    && !file_matches(&target, &b.orig_sha256, b.orig_size)
                    && !file_matches(&target, &rec.sha256, rec.size)
                {
                    // Game updated its original DLL while disabled: preserve it
                    // as the new backup before re-swapping.
                    let (disk_sha, disk_size) = sha256_file_with_size(&target)?;
                    ensure_verified_backup(backups_dir, &target, &disk_sha, disk_size)?;
                    let orig_version = pe::read_file_version(&target).map(|v| v.to_string());
                    updated_backups[b_idx] = BackupRecord {
                        path: rec.path.clone(),
                        orig_sha256: disk_sha,
                        orig_size: disk_size,
                        orig_version,
                    };
                }
                journal::copy_file_atomic_pub(&blob, &target)?;
            } else {
                let disabled = disabled_path_for(&dir, &rec.path);
                if journal::exists(&target) {
                    if !file_matches(&target, &rec.sha256, rec.size) {
                        bail!(ReshadeError::DllTaken {
                            name: rec.path.to_string_lossy().into_owned(),
                        });
                    }
                } else if journal::exists(&disabled) {
                    std::fs::rename(&disabled, &target)
                        .with_context(|| format!("Could not rename {}", disabled.display()))?;
                } else {
                    journal::copy_file_atomic_pub(&blob, &target)?;
                }
            }
        }
    }

    manifest.backups = updated_backups;
    manifest.enabled = enabled;
    journal::save_manifest(journal_path, manifest)?;
    Ok(skipped)
}

/// Remove Irori's DLSS / NGX installation for one game:
/// - Restores original game DLLs from verified backups (leaving externally
///   patched files intact in `RemoveReport.kept`).
/// - Removes unmodified added-only DLLs and empty `created_dirs`.
/// - Deletes `journal_path` and prunes unreferenced backup blobs.
///
/// Blocking. Caller must hold the global DLSS store mutex so concurrent game
/// swaps cannot race with `prune_unreferenced_backups`.
pub fn remove_dlss(
    journal_path: &Path,
    backups_dir: &Path,
    journals_root: &Path,
    manifest: &Manifest,
    guard: &dyn Fn(&Path) -> Result<()>,
) -> Result<RemoveReport> {
    manifest.checked()?;
    guard(&manifest.dir)?;
    let mut report = RemoveReport::default();

    for rec in manifest.files.iter().rev() {
        ensure_no_symlinks(&manifest.dir, &rec.path)?;
        let target = manifest.dir.join(&rec.path);
        let disabled = disabled_path_for(&manifest.dir, &rec.path);
        if let Some(backup) = manifest.backups.iter().find(|b| b.path == rec.path) {
            if manifest.enabled {
                if file_matches(&target, &rec.sha256, rec.size) {
                    restore_from_backup(backups_dir, backup, &target)?;
                    report.removed += 1;
                } else if file_matches(&target, &backup.orig_sha256, backup.orig_size) {
                    report.removed += 1;
                } else {
                    // External game patch modified the file: keep it untouched.
                    report.kept.push(rec.path.clone());
                }
            } else if file_matches(&target, &backup.orig_sha256, backup.orig_size) {
                report.removed += 1;
            } else {
                report.kept.push(rec.path.clone());
            }
        } else {
            let path = if manifest.enabled { &target } else { &disabled };
            if !journal::exists(path) {
                continue;
            }
            if file_matches(path, &rec.sha256, rec.size) {
                std::fs::remove_file(path)
                    .with_context(|| format!("Could not delete {}", path.display()))?;
                report.removed += 1;
            } else {
                report.kept.push(rec.path.clone());
            }
        }
    }

    for rel in manifest.created_dirs.iter().rev() {
        if let Err(e) = std::fs::remove_dir(manifest.dir.join(rel)) {
            tracing::debug!("keeping non-empty dir {}: {e}", rel.display());
        }
    }
    report.kept.reverse();

    match std::fs::remove_file(journal_path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(e).with_context(|| format!("Could not delete {}", journal_path.display()));
        }
    }

    prune_unreferenced_backups(backups_dir, journals_root);
    Ok(report)
}

/// Delete backup blobs under `backups_dir` no longer referenced by any
/// `GraphicsMod::Dlss` manifest under `journals_root`.
pub(crate) fn prune_unreferenced_backups(backups_dir: &Path, journals_root: &Path) {
    let Ok(blobs) = std::fs::read_dir(backups_dir) else {
        return;
    };
    let mut referenced: HashSet<String> = HashSet::new();
    if let Ok(runners) = std::fs::read_dir(journals_root) {
        for runner in runners.flatten() {
            if !runner.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let name = runner.file_name();
            if name.eq_ignore_ascii_case("library") || name.eq_ignore_ascii_case("backups") {
                continue;
            }
            let Ok(files) = std::fs::read_dir(runner.path()) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                if let Ok(Some(m)) = journal::load(&path)
                    && m.kind == GraphicsMod::Dlss
                {
                    for b in m.backups {
                        referenced.insert(b.orig_sha256);
                    }
                }
            }
        }
    }

    for entry in blobs.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("bin") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !referenced.contains(stem)
            && let Err(e) = std::fs::remove_file(&path)
        {
            tracing::debug!("pruning backup blob {}: {e}", path.display());
        }
    }
}
