//! Blocking filesystem operations for the hex patcher: candidate discovery,
//! SHA-256 verified backup journal, atomic apply, restore, and post-update re-apply.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Paths};

use super::pattern::{self, MAX_PREVIEW_MATCHES, MAX_SCAN_FILE_BYTES, parse_hex_pattern};
use super::{
    HexApplyRequest, HexBackupState, HexCandidateBinary, HexFileEntry, HexFileStatus, HexManifest,
    HexPatchMode, HexPatchRecord, HexReapplyReport,
};

pub(super) fn backup_dir_for(id: &GameId) -> PathBuf {
    let safe_app = irori_settings_schema::hud::sanitize_game_id_for_filename(&id.app_name);
    Paths::get()
        .data
        .join("hex-backups")
        .join(format!("{}_{}", id.runner.id(), safe_app))
}

fn manifest_path(backup_dir: &Path) -> PathBuf {
    backup_dir.join("manifest.json")
}

pub(super) fn load_manifest(backup_dir: &Path) -> Result<HexManifest> {
    let path = manifest_path(backup_dir);
    if !path.is_file() {
        return Ok(HexManifest {
            version: 1,
            entries: Vec::new(),
        });
    }
    let text = fs::read_to_string(&path)
        .with_context(|| format!("Cannot read hex patch manifest '{}'", path.display()))?;
    let manifest: HexManifest = irori_core_io::json_store::from_str(&text)
        .with_context(|| format!("Invalid hex patch manifest '{}'", path.display()))?;
    Ok(manifest)
}

pub(super) fn save_manifest(backup_dir: &Path, manifest: &HexManifest) -> Result<()> {
    fs::create_dir_all(backup_dir)?;
    let path = manifest_path(backup_dir);
    let tmp = backup_dir.join(format!(".manifest.{}.tmp", uuid::Uuid::new_v4().simple()));
    let json = serde_json::to_string_pretty(manifest)?;
    fs::write(&tmp, json)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Canonicalize `target` and verify it sits inside `game_root` (preventing
/// accidental edits outside the game's directory).
pub(super) fn validate_target_inside_root(
    game_root: &Path,
    target: &Path,
) -> Result<(PathBuf, String)> {
    let root_canon = fs::canonicalize(game_root)
        .with_context(|| format!("Game folder '{}' does not exist", game_root.display()))?;
    let target_canon = fs::canonicalize(target)
        .with_context(|| format!("Target file '{}' does not exist", target.display()))?;
    if !target_canon.is_file() {
        bail!("'{}' is not a regular file", target.display());
    }
    let rel = target_canon
        .strip_prefix(&root_canon)
        .map_err(|_| anyhow::anyhow!("Selected file must be inside the game's install folder"))?
        .to_string_lossy()
        .replace('\\', "/");
    Ok((target_canon, rel))
}

pub(super) fn compute_entry_status(backup_dir: &Path, entry: HexFileEntry) -> HexFileStatus {
    let backup_exists = backup_dir.join(&entry.backup_file).is_file();
    let state = match pattern::sha256_file(&entry.abs_path) {
        Ok(cur) if cur == entry.patched_sha256 => HexBackupState::BackedUp,
        Ok(cur) if cur == entry.original_sha256 => HexBackupState::Untouched,
        _ => HexBackupState::ModifiedExternally,
    };
    HexFileStatus {
        entry,
        state,
        backup_exists,
    }
}

/// Discover candidate executables and key DLLs inside `game_root`, putting the
/// smart-detected main executable (such as Unreal's `*-Win64-Shipping.exe`) first.
pub(super) fn discover_candidates(
    game_root: &Path,
    configured_exe: Option<&Path>,
) -> Vec<HexCandidateBinary> {
    let root_canon = fs::canonicalize(game_root).unwrap_or_else(|_| game_root.to_path_buf());
    let empty_compat = irori_reshade::CompatList::default();
    let recommended =
        irori_reshade::detect::detect(&root_canon, configured_exe, None, &empty_compat)
            .ok()
            .and_then(|d| fs::canonicalize(&d.exe).ok().or(Some(d.exe)));

    const SKIP_DIRS: &[&str] = &[
        "_commonredist",
        "commonredist",
        "redist",
        "redists",
        "__installer",
        "installer",
        "directx",
        "dotnet",
        "vcredist",
        "easyanticheat",
        "battleye",
        "crashreporter",
        "reshade-shaders",
        "content",
        "paks",
        "shaders",
        "movies",
        "audio",
        ".git",
    ];
    const MAX_DEPTH: usize = 4;
    const MAX_FILES: usize = 32;

    let mut exes: Vec<HexCandidateBinary> = Vec::new();
    let mut dlls: Vec<HexCandidateBinary> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root_canon.clone(), 0)];
    let mut visited = 0usize;

    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited += 1;
            if visited > 25_000 {
                break;
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if depth < MAX_DEPTH {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if !SKIP_DIRS.contains(&name.as_str()) {
                        stack.push((path, depth + 1));
                    }
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase);
            let is_exe = matches!(ext.as_deref(), Some("exe"));
            let is_dll = matches!(ext.as_deref(), Some("dll" | "so" | "dylib"));
            if !is_exe && !is_dll {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let size = meta.len();
            if size == 0 || size > MAX_SCAN_FILE_BYTES {
                continue;
            }
            let lower_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if is_exe
                && (lower_name.starts_with("unins")
                    || lower_name.contains("crash")
                    || lower_name.contains("redist")
                    || lower_name.contains("setup")
                    || lower_name.contains("prereq"))
            {
                continue;
            }
            let canon = fs::canonicalize(&path).unwrap_or(path);
            let rel = canon
                .strip_prefix(&root_canon)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| lower_name.clone());
            let is_rec = recommended.as_ref().is_some_and(|r| r == &canon);
            let item = HexCandidateBinary {
                path: canon,
                rel_path: rel,
                size_bytes: size,
                recommended: is_rec,
            };
            if is_exe {
                exes.push(item);
            } else if size >= 512 * 1024 {
                // Only surface substantial game/engine DLLs (e.g. UnityPlayer.dll, GameAssembly.dll)
                dlls.push(item);
            }
        }
    }

    irori_core::util::sort_by(&mut exes, |a, b| {
        b.recommended
            .cmp(&a.recommended)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });
    irori_core::util::sort_by_key(&mut dlls, |b| std::cmp::Reverse(b.size_bytes));

    let mut out = Vec::new();
    for item in exes.into_iter().take(20) {
        out.push(item);
    }
    for item in dlls.into_iter().take(MAX_FILES.saturating_sub(out.len())) {
        out.push(item);
    }
    // If recommended binary wasn't caught (for instance a native Linux binary with no extension),
    // include it at the top.
    if let Some(rec) = recommended
        && rec.is_file()
        && !out.iter().any(|c| c.path == rec)
        && let Ok(meta) = fs::metadata(&rec)
        && meta.len() <= MAX_SCAN_FILE_BYTES
    {
        let rel = rec
            .strip_prefix(&root_canon)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| rec.display().to_string());
        out.insert(
            0,
            HexCandidateBinary {
                path: rec,
                rel_path: rel,
                size_bytes: meta.len(),
                recommended: true,
            },
        );
    }
    out
}

/// Identical files with the same basename can share one stored original.
pub(super) fn remove_unused_backup(dir: &Path, manifest: &HexManifest, name: &str) {
    if manifest
        .entries
        .iter()
        .any(|entry| entry.backup_file == name)
        || !matches!(Path::new(name).file_name().and_then(|n| n.to_str()), Some(file) if file == name)
    {
        return;
    }
    if let Err(error) = fs::remove_file(dir.join(name))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "could not remove unused game backup");
    }
}

/// Core blocking implementation of applying a patch with automatic SHA-256 backup.
pub(crate) fn apply_patch_in(
    backup_dir: &Path,
    game_root: &Path,
    req: &HexApplyRequest,
) -> Result<HexFileStatus> {
    apply_record(backup_dir, game_root, req, false)
}

fn apply_record(
    backup_dir: &Path,
    game_root: &Path,
    req: &HexApplyRequest,
    reapply: bool,
) -> Result<HexFileStatus> {
    let (target_canon, rel_path) = validate_target_inside_root(game_root, &req.target)?;
    let mut manifest = load_manifest(backup_dir)?;

    type OwnedEdits = Vec<(u64, Vec<Option<u8>>)>;
    let (canonical_mode, edits_owned): (HexPatchMode, OwnedEdits) = match &req.mode {
        HexPatchMode::FindReplace { find, replace } => {
            let find_pat = parse_hex_pattern(find)?;
            let rep_pat = parse_hex_pattern(replace)?;
            if find_pat.len() != rep_pat.len() {
                bail!(
                    "Find ({} bytes) and Replace ({} bytes) must have the exact same byte length",
                    find_pat.len(),
                    rep_pat.len()
                );
            }
            let scan = pattern::scan_file(&target_canon, &find_pat)?;
            if scan.total_matches == 0 {
                bail!("Pattern not found in '{}'", rel_path);
            }
            let offsets: Vec<u64> = if req.selected_offsets.is_empty() {
                if scan.total_matches > MAX_PREVIEW_MATCHES {
                    bail!(
                        "Pattern matched {} times (more than the safe limit of {}); narrow the pattern before applying",
                        scan.total_matches,
                        MAX_PREVIEW_MATCHES
                    );
                }
                scan.matches.iter().map(|m| m.offset).collect()
            } else {
                let valid: HashSet<u64> = scan.matches.iter().map(|m| m.offset).collect();
                for &off in &req.selected_offsets {
                    if !valid.contains(&off) {
                        bail!("Selected offset 0x{off:X} no longer matches the pattern");
                    }
                }
                req.selected_offsets.clone()
            };
            let edits = offsets
                .iter()
                .map(|&off| (off, rep_pat.bytes.clone()))
                .collect();
            (
                HexPatchMode::FindReplace {
                    find: find_pat.format_canonical(),
                    replace: rep_pat.format_canonical(),
                },
                edits,
            )
        }
        HexPatchMode::AtOffset { offset, replace } => {
            let rep_pat = parse_hex_pattern(replace)?;
            if !rep_pat.has_concrete_byte() {
                bail!("Replacement bytes must include at least one concrete byte");
            }
            let _ = pattern::preview_offset(&target_canon, *offset, rep_pat.len())?;
            (
                HexPatchMode::AtOffset {
                    offset: *offset,
                    replace: rep_pat.format_canonical(),
                },
                vec![(*offset, rep_pat.bytes)],
            )
        }
    };

    // Ensure an untouched backup exists before modifying the file.
    let existing_ix = manifest
        .entries
        .iter()
        .position(|e| e.rel_path == rel_path || e.abs_path == target_canon);

    let need_fresh_backup = match existing_ix {
        None => true,
        Some(ix) => {
            let entry = &manifest.entries[ix];
            let backup_path = backup_dir.join(&entry.backup_file);
            let cur = pattern::sha256_file(&target_canon)?;
            let external = cur != entry.patched_sha256 && cur != entry.original_sha256;
            if external && !reapply {
                bail!("This file changed outside Irori. Review the update before applying a patch");
            }
            external || !backup_path.is_file()
        }
    };

    let (backup_file, original_sha256, mut patches) = if need_fresh_backup {
        fs::create_dir_all(backup_dir)?;
        let orig_sha = pattern::sha256_file(&target_canon)?;
        let fname = target_canon
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("binary");
        let prefix: String = orig_sha.chars().take(16).collect();
        let backup_name = format!("{prefix}-{fname}");
        let backup_path = backup_dir.join(&backup_name);
        if !backup_path.is_file() {
            fs::copy(&target_canon, &backup_path).with_context(|| {
                format!(
                    "Could not create backup of '{}' before patching",
                    target_canon.display()
                )
            })?;
        }
        (backup_name, orig_sha, Vec::new())
    } else if let Some(ix) = existing_ix {
        let e = &manifest.entries[ix];
        (
            e.backup_file.clone(),
            e.original_sha256.clone(),
            e.patches.clone(),
        )
    } else {
        bail!("Internal manifest state error");
    };

    let edit_refs: Vec<(u64, &[Option<u8>])> = edits_owned
        .iter()
        .map(|(off, bytes)| (*off, bytes.as_slice()))
        .collect();
    let patched_sha256 = pattern::apply_to_file_atomic(&target_canon, &edit_refs)?;

    let label = if req.label.trim().is_empty() {
        match &canonical_mode {
            HexPatchMode::FindReplace { find, replace } => format!("{find} -> {replace}"),
            HexPatchMode::AtOffset { offset, replace } => format!("0x{offset:X}: {replace}"),
        }
    } else {
        req.label.trim().to_string()
    };
    let applied_offsets: Vec<u64> = edits_owned.iter().map(|(off, _)| *off).collect();
    patches.push(HexPatchRecord {
        id: uuid::Uuid::new_v4().to_string(),
        label,
        mode: canonical_mode,
        offsets: applied_offsets,
        applied_at: chrono::Utc::now().to_rfc3339(),
    });

    let entry = HexFileEntry {
        rel_path,
        abs_path: target_canon,
        backup_file,
        original_sha256,
        patched_sha256,
        patches,
    };
    if let Some(ix) = existing_ix {
        manifest.entries[ix] = entry.clone();
    } else {
        manifest.entries.push(entry.clone());
    }
    save_manifest(backup_dir, &manifest)?;
    Ok(compute_entry_status(backup_dir, entry))
}

/// Restore one file byte-for-byte from its SHA-256 verified backup and clean up
/// the backup record once restored.
pub(crate) fn restore_file_in(backup_dir: &Path, game_root: &Path, target: &Path) -> Result<()> {
    let (target_canon, rel_path) = validate_target_inside_root(game_root, target)?;
    let mut manifest = load_manifest(backup_dir)?;
    let Some(ix) = manifest
        .entries
        .iter()
        .position(|e| e.rel_path == rel_path || e.abs_path == target_canon)
    else {
        bail!("No backup recorded for '{rel_path}'");
    };
    let entry = manifest.entries[ix].clone();
    let backup_path = backup_dir.join(&entry.backup_file);
    if !backup_path.is_file() {
        bail!("Backup file '{}' is missing", backup_path.display());
    }
    if pattern::sha256_file(&target_canon)? != entry.patched_sha256 {
        bail!("File changed outside Irori. The updated file was kept");
    }
    let backup_sha = pattern::sha256_file(&backup_path)?;
    if backup_sha != entry.original_sha256 {
        bail!("Backup integrity check failed (SHA-256 mismatch); refusing to overwrite game file");
    }

    let parent = target_canon
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Target file has no parent directory"))?;
    let fname = target_canon
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("binary");
    let tmp = parent.join(format!(
        ".{fname}.irori-restore-{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let perms = fs::metadata(&target_canon)?.permissions();
    fs::copy(&backup_path, &tmp)?;
    let _ = fs::set_permissions(&tmp, perms);
    if let Err(e) = fs::rename(&tmp, &target_canon) {
        let _ = fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("Could not restore '{}'", target_canon.display()));
    }

    manifest.entries.remove(ix);
    save_manifest(backup_dir, &manifest)?;
    remove_unused_backup(backup_dir, &manifest, &entry.backup_file);
    Ok(())
}

/// Re-apply every saved `FindReplace` recipe onto an externally updated binary,
/// creating a fresh backup of the updated original first.
pub(crate) fn reapply_file_in(
    backup_dir: &Path,
    game_root: &Path,
    target: &Path,
) -> Result<HexReapplyReport> {
    let (target_canon, rel_path) = validate_target_inside_root(game_root, target)?;
    let manifest = load_manifest(backup_dir)?;
    let Some(old_entry) = manifest
        .entries
        .into_iter()
        .find(|entry| entry.rel_path == rel_path || entry.abs_path == target_canon)
    else {
        bail!("No saved patches recorded for '{rel_path}'");
    };
    let current = pattern::sha256_file(&target_canon)?;
    if current == old_entry.original_sha256 || current == old_entry.patched_sha256 {
        bail!("This file no longer has an external update");
    }

    // apply_record creates a fresh original for the updated file only after a
    // recipe actually matches. Keep the old journal until that has succeeded.
    let mut applied = 0usize;
    let mut skipped = Vec::new();
    for rec in old_entry.patches {
        match &rec.mode {
            HexPatchMode::FindReplace { .. } => {
                let req = HexApplyRequest {
                    target: target_canon.clone(),
                    label: rec.label.clone(),
                    mode: rec.mode.clone(),
                    selected_offsets: Vec::new(),
                };
                match apply_record(backup_dir, game_root, &req, applied == 0) {
                    Ok(_) => applied += 1,
                    Err(_) => skipped.push(rec.label),
                }
            }
            HexPatchMode::AtOffset { .. } => {
                // Exact offsets usually shift after a game update; never blindly
                // overwrite shifted offsets.
                skipped.push(rec.label);
            }
        }
    }
    if applied > 0 {
        let manifest = load_manifest(backup_dir)?;
        remove_unused_backup(backup_dir, &manifest, &old_entry.backup_file);
    }
    Ok(HexReapplyReport { applied, skipped })
}
