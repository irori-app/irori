//! Safe filesystem, MD5, atomic write, and `archive_guard`-checked zip I/O
//! for RomM save and save-state synchronization.

use std::collections::HashSet;
use std::io::{Cursor, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, Result, bail};
use irori_core::paths;
use irori_core_io::{archive_guard, fs_guard, fs_part};
use irori_engines::saves::{SaveTarget, SaveTargetKind, matches_state_file};
use irori_romm_api::{MAX_SAVE_BYTES, MAX_ZIP_HASH_ENTRIES, md5_hex, zip_content_md5_hex};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Local save payload prepared for negotiation and optional upload.
#[derive(Debug, Clone)]
pub(crate) struct LocalSavePayload {
    pub file_name: String,
    pub bytes: Vec<u8>,
    pub content_hash: String,
    pub updated_at_unix: u64,
    pub file_size_bytes: u64,
}

/// Read local save payload for `target` on a blocking thread.
///
/// Returns `Ok(None)` when no local save exists yet.
pub(crate) fn read_local_save(target: &SaveTarget) -> Result<Option<LocalSavePayload>> {
    match &target.kind {
        SaveTargetKind::SingleFile { .. } => {
            let Some(path) = target.existing_single_save() else {
                return Ok(None);
            };
            let meta = std::fs::symlink_metadata(&path)
                .with_context(|| format!("inspecting {}", path.display()))?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                bail!("Refusing to read non-regular save file {}", path.display());
            }
            if meta.len() > MAX_SAVE_BYTES as u64 {
                bail!(
                    "Local save file {} exceeds the {} MiB safety limit",
                    path.display(),
                    MAX_SAVE_BYTES / (1024 * 1024)
                );
            }
            let bytes = std::fs::read(&path)
                .with_context(|| format!("reading save file {}", path.display()))?;
            let content_hash = md5_hex(&bytes);
            let updated_at_unix = file_mtime_unix(&meta);
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("save.srm")
                .to_string();
            let file_size_bytes = bytes.len() as u64;
            Ok(Some(LocalSavePayload {
                file_name,
                bytes,
                content_hash,
                updated_at_unix,
                file_size_bytes,
            }))
        }
        SaveTargetKind::GameDirectory { save_dir, .. } => pack_directory_save(save_dir),
        SaveTargetKind::SharedContainer { reason, .. } | SaveTargetKind::Unsupported { reason } => {
            bail!("{reason}")
        }
    }
}

/// Write a downloaded save payload safely onto disk via sibling `.irori-sync.part`
/// and atomic rename, verifying expected MD5 when provided and validating every
/// zip entry with `irori_core::archive_guard`.
pub(crate) fn write_downloaded_save(
    target: &SaveTarget,
    bytes: &[u8],
    remote_file_name: Option<&str>,
    expected_md5: Option<&str>,
) -> Result<String> {
    if bytes.len() > MAX_SAVE_BYTES {
        bail!(
            "Downloaded save exceeds the {} MiB safety limit",
            MAX_SAVE_BYTES / (1024 * 1024)
        );
    }
    match &target.kind {
        SaveTargetKind::SingleFile { save_dir, .. } => {
            let actual_md5 = md5_hex(bytes);
            verify_expected_md5(expected_md5, &actual_md5)?;
            let dest = target
                .destination_single_save(remote_file_name)
                .context("Could not determine destination save file path")?;
            write_atomic_confined(save_dir, &dest, bytes)?;
            Ok(actual_md5)
        }
        SaveTargetKind::GameDirectory {
            save_dir, scoped, ..
        } => {
            let actual_md5 = zip_content_md5_hex(bytes)
                .context("Downloaded directory save is not a valid zip archive")?;
            verify_expected_md5(expected_md5, &actual_md5)?;
            extract_zip_atomic(save_dir, bytes, *scoped)?;
            Ok(actual_md5)
        }
        SaveTargetKind::SharedContainer { reason, .. } | SaveTargetKind::Unsupported { reason } => {
            bail!("{reason}")
        }
    }
}

/// Resolve a safe destination path inside `states_dir` for a remote save-state
/// filename, rejecting path traversal and enforcing state naming conventions.
pub(crate) fn safe_state_destination(
    target: &SaveTarget,
    remote_file_name: &str,
) -> Result<PathBuf> {
    let states_dir = target
        .states_dir()
        .context("Save-state directory is not configured for this emulator")?;
    let prefix = target
        .state_prefix()
        .context("Game prefix could not be determined for save state")?;
    let state_kind = target.state_kind();

    let raw_base = remote_file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    if raw_base.is_empty()
        || raw_base == "."
        || raw_base == ".."
        || raw_base.contains('\0')
        || raw_base.contains("..")
    {
        bail!("Rejected unsafe save-state filename from RomM");
    }

    let sanitized = paths::sanitize(raw_base);
    if sanitized.is_empty() || sanitized.starts_with('.') {
        bail!("Rejected invalid save-state filename from RomM");
    }

    let final_name = if matches_state_file(&sanitized, prefix, state_kind) {
        sanitized
    } else if let Some(ext_idx) = sanitized.rfind('.') {
        let suffix = sanitized.get(ext_idx..).unwrap_or("");
        let candidate = format!("{prefix}{suffix}");
        if matches_state_file(&candidate, prefix, state_kind) {
            candidate
        } else {
            bail!("Remote save state '{sanitized}' does not match this emulator's state format");
        }
    } else {
        bail!("Remote save state '{sanitized}' has no recognized extension");
    };

    Ok(states_dir.join(final_name))
}

/// Write a save-state file atomically inside `states_dir` with parent-dir
/// containment verification.
pub(crate) fn write_atomic_state(
    states_dir: &Path,
    dest: &Path,
    bytes: &[u8],
    expected_md5: Option<&str>,
) -> Result<String> {
    if bytes.len() > MAX_SAVE_BYTES {
        bail!(
            "Downloaded save state exceeds the {} MiB safety limit",
            MAX_SAVE_BYTES / (1024 * 1024)
        );
    }
    let actual_md5 = md5_hex(bytes);
    verify_expected_md5(expected_md5, &actual_md5)?;
    write_atomic_confined(states_dir, dest, bytes)?;
    Ok(actual_md5)
}

fn verify_expected_md5(expected: Option<&str>, actual: &str) -> Result<()> {
    if let Some(exp) = expected.map(str::trim).filter(|s| !s.is_empty())
        && !exp.eq_ignore_ascii_case(actual)
    {
        bail!("Downloaded save checksum mismatch (expected {exp}, got {actual})");
    }
    Ok(())
}

fn write_atomic_confined(root_dir: &Path, dest: &Path, bytes: &[u8]) -> Result<()> {
    if dest.components().any(|c| c == Component::ParentDir) {
        bail!("Refusing to write unsafe save path {}", dest.display());
    }
    std::fs::create_dir_all(root_dir)
        .with_context(|| format!("creating save directory {}", root_dir.display()))?;
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .context("Save destination has no parent directory")?;
    std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;

    let root_canon = std::fs::canonicalize(root_dir)
        .with_context(|| format!("resolving {}", root_dir.display()))?;
    let parent_canon =
        std::fs::canonicalize(parent).with_context(|| format!("resolving {}", parent.display()))?;
    if parent_canon != root_canon && !parent_canon.starts_with(&root_canon) {
        bail!(
            "Refusing to write save outside {} ({})",
            root_dir.display(),
            dest.display()
        );
    }

    if let Ok(meta) = std::fs::symlink_metadata(dest)
        && meta.file_type().is_symlink()
    {
        bail!("Refusing to overwrite symbolic link at {}", dest.display());
    }

    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .context("Save destination has no filename")?;
    let part = parent_canon.join(format!(".{file_name}.irori-sync.part"));
    {
        let mut f =
            std::fs::File::create(&part).with_context(|| format!("creating {}", part.display()))?;
        f.write_all(bytes)
            .with_context(|| format!("writing {}", part.display()))?;
    }
    fs_part::finalize_part(&part, &parent_canon.join(file_name)).with_context(|| {
        if let Err(rm_err) = std::fs::remove_file(&part) {
            tracing::debug!("removing partial RomM save {}: {rm_err}", part.display());
        }
        format!("replacing {}", dest.display())
    })?;
    Ok(())
}

fn pack_directory_save(save_dir: &Path) -> Result<Option<LocalSavePayload>> {
    if !save_dir.is_dir() {
        return Ok(None);
    }
    let mut rel_files: Vec<(String, PathBuf, u64)> = Vec::new();
    let mut stack = vec![save_dir.to_path_buf()];
    let mut total_bytes: u64 = 0;

    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir)
            .with_context(|| format!("reading save directory {}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_dir() {
                stack.push(path);
            } else if meta.file_type().is_file() {
                let rel = path
                    .strip_prefix(save_dir)
                    .with_context(|| format!("relativizing {}", path.display()))?;
                let rel_posix = rel.to_string_lossy().replace('\\', "/");
                total_bytes = total_bytes.saturating_add(meta.len());
                if total_bytes > MAX_SAVE_BYTES as u64 {
                    bail!(
                        "Local save directory {} exceeds the {} MiB safety limit",
                        save_dir.display(),
                        MAX_SAVE_BYTES / (1024 * 1024)
                    );
                }
                rel_files.push((rel_posix, path, file_mtime_unix(&meta)));
                if rel_files.len() > MAX_ZIP_HASH_ENTRIES {
                    bail!("Local save directory exceeds maximum entry limit");
                }
            }
        }
    }

    if rel_files.is_empty() {
        return Ok(None);
    }
    rel_files.sort_by(|a, b| a.0.cmp(&b.0));

    let latest_mtime = rel_files.iter().map(|f| f.2).max().unwrap_or(0);
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (rel_posix, path, _) in &rel_files {
            writer
                .start_file(rel_posix, opts)
                .with_context(|| format!("adding {rel_posix} to save archive"))?;
            let data =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            writer
                .write_all(&data)
                .with_context(|| format!("writing {rel_posix} to save archive"))?;
        }
        writer.finish().context("finalizing save archive")?;
    }

    let bytes = cursor.into_inner();
    let content_hash = zip_content_md5_hex(&bytes)?;
    let dir_name = save_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(paths::sanitize)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "save".to_string());
    let file_size_bytes = bytes.len() as u64;
    Ok(Some(LocalSavePayload {
        file_name: format!("{dir_name}.zip"),
        bytes,
        content_hash,
        updated_at_unix: latest_mtime,
        file_size_bytes,
    }))
}

fn extract_zip_atomic(save_dir: &Path, zip_bytes: &[u8], scoped: bool) -> Result<()> {
    let mut archive = ZipArchive::new(Cursor::new(zip_bytes))
        .context("Downloaded save is not a valid zip archive")?;
    if archive.len() > MAX_ZIP_HASH_ENTRIES {
        bail!("Downloaded save archive exceeds maximum entry limit");
    }

    std::fs::create_dir_all(save_dir)
        .with_context(|| format!("creating save directory {}", save_dir.display()))?;

    let mut total_extracted: usize = 0;
    let mut staged: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut archive_rel_paths: HashSet<PathBuf> = HashSet::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .with_context(|| format!("reading save archive entry {i}"))?;
        if entry.is_symlink() {
            bail!("Refusing to extract symbolic link from downloaded save archive");
        }
        let raw_name = entry
            .name()
            .map_err(|err| anyhow::anyhow!("invalid archive entry name: {err}"))?
            .into_owned();
        let rel = archive_guard::zip_entry_path(entry.enclosed_name(), Some(&raw_name))
            .with_context(|| format!("unsafe path in downloaded save archive: {raw_name}"))?;
        archive_guard::ensure_no_symlinks(save_dir, &rel)?;
        if entry.is_dir() {
            continue;
        }
        let mut buf = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let n = entry.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            total_extracted = total_extracted.saturating_add(n);
            if total_extracted > MAX_SAVE_BYTES {
                bail!("Downloaded save archive exceeds maximum uncompressed size");
            }
            if let Some(slice) = chunk.get(..n) {
                buf.extend_from_slice(slice);
            }
        }
        archive_rel_paths.insert(rel.clone());
        staged.push((save_dir.join(rel), buf));
    }

    for (dest, data) in staged {
        write_atomic_confined(save_dir, &dest, &data)?;
    }
    if scoped {
        let resolved = std::fs::canonicalize(save_dir).unwrap_or_else(|_| save_dir.to_path_buf());
        let home_pb = paths::expand_home("~");
        let home = (home_pb.as_os_str() != "~")
            .then(|| std::fs::canonicalize(&home_pb).unwrap_or(home_pb));
        let mut protected = Vec::new();
        if let Some(p) = irori_core::Paths::try_get() {
            for base in [&p.config, &p.data, &p.cache] {
                protected.push(std::fs::canonicalize(base).unwrap_or_else(|_| base.clone()));
            }
        }
        match fs_guard::check_deletable(&resolved, home.as_deref(), &protected) {
            Ok(()) => prune_stale_directory_files(save_dir, &archive_rel_paths)?,
            Err(err) => {
                tracing::warn!(
                    "skipping stale-file pruning in {}: {err:#}",
                    save_dir.display()
                );
            }
        }
    }
    Ok(())
}

/// Remove regular files inside `save_dir` that were absent from the downloaded
/// archive (never following symlinks), then drop newly emptied subdirectories,
/// so the on-disk directory matches the archive's canonical MD5 on next sync.
fn prune_stale_directory_files(save_dir: &Path, keep_rel: &HashSet<PathBuf>) -> Result<()> {
    let mut dirs_to_check = Vec::new();
    let mut stack = vec![save_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir)
            .with_context(|| format!("reading save directory {}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_dir() {
                dirs_to_check.push(path.clone());
                stack.push(path);
            } else if meta.file_type().is_file()
                && let Ok(rel) = path.strip_prefix(save_dir)
                && !keep_rel.contains(rel)
            {
                std::fs::remove_file(&path)
                    .with_context(|| format!("removing stale save file {}", path.display()))?;
            }
        }
    }
    // Remove emptied subdirectories deepest-first; non-empty dirs are ignored.
    dirs_to_check.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for dir in dirs_to_check {
        if let Err(err) = std::fs::remove_dir(&dir) {
            tracing::debug!("keeping non-empty save subdir {}: {err}", dir.display());
        }
    }
    Ok(())
}

pub(crate) fn file_mtime_unix(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
