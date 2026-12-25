//! Manifest inspection and streaming extraction for `.tar.zst` prefix backups.

use std::fs::{self, File};
use std::io::{BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::archive_guard;
use irori_core::fs_guard;
use irori_core::process::CancellationToken;

use super::super::bundle::LIBRARY_BACKUP_ENTRY;
use super::super::repair::{HostUserDirs, repair_restored_prefix};
use super::{
    COPY_CHUNK_BYTES, MANIFEST_ENTRY_NAME, MAX_MANIFEST_BYTES, PREFIX_BACKUP_FORMAT,
    PREFIX_BACKUP_VERSION, PrefixArchiveProgress, PrefixManifest,
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Read only `prefix-backup.json` from a `.tar.zst` archive without unpacking
/// the prefix contents. Inspects only the first entry so a mismatched archive
/// fails immediately without decompressing gigabytes. Blocking.
pub fn read_prefix_manifest(archive_path: &Path) -> Result<PrefixManifest> {
    let file = File::open(archive_path)
        .with_context(|| format!("Cannot open {}", archive_path.display()))?;
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))
        .context("This file is not a valid .tar.zst prefix backup")?;
    let mut archive = tar::Archive::new(decoder);
    let mut entries = archive.entries().context("Cannot read prefix archive")?;
    let Some(first) = entries.next() else {
        bail!("This archive is empty");
    };
    let entry = first.context("Corrupt entry in prefix archive")?;
    let path = entry.path().context("Invalid path in prefix archive")?;
    if path == Path::new(LIBRARY_BACKUP_ENTRY) {
        bail!("This file is a library backup archive, not a single Wine prefix backup");
    }
    if path != Path::new(MANIFEST_ENTRY_NAME) {
        bail!("This archive does not start with an Irori prefix backup manifest");
    }
    if entry.size() > MAX_MANIFEST_BYTES {
        bail!("Prefix backup manifest exceeds size limit");
    }
    let mut text = String::new();
    entry
        .take(MAX_MANIFEST_BYTES)
        .read_to_string(&mut text)
        .context("Cannot read prefix backup manifest")?;
    let manifest: PrefixManifest =
        irori_core::json_store::from_str(&text).context("Invalid prefix backup manifest JSON")?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

fn validate_manifest(manifest: &PrefixManifest) -> Result<()> {
    if manifest.format != PREFIX_BACKUP_FORMAT {
        bail!("This file is not an Irori prefix backup");
    }
    if manifest.version > PREFIX_BACKUP_VERSION {
        bail!("This prefix backup was made by a newer Irori; update Irori to restore it");
    }
    Ok(())
}

/// Unpack a `.tar.zst` prefix archive into `dest_dir`, strictly enforcing
/// [`archive_guard`] on every entry and repairing host-specific symlinks and
/// user folders before atomically placing the prefix. Blocking and cancellable.
pub fn unpack_prefix(
    archive_path: &Path,
    dest_dir: &Path,
    overwrite: bool,
    cancel: &CancellationToken,
    on_progress: &mut dyn FnMut(PrefixArchiveProgress),
) -> Result<PrefixManifest> {
    let host = HostUserDirs::current();
    unpack_prefix_with_host(
        archive_path,
        dest_dir,
        overwrite,
        host.as_ref(),
        cancel,
        on_progress,
    )
}

pub(crate) fn unpack_prefix_with_host(
    archive_path: &Path,
    dest_dir: &Path,
    overwrite: bool,
    host: Option<&HostUserDirs>,
    cancel: &CancellationToken,
    on_progress: &mut dyn FnMut(PrefixArchiveProgress),
) -> Result<PrefixManifest> {
    if dest_dir.as_os_str().is_empty() || dest_dir.parent().is_none() {
        bail!("Invalid target prefix folder: {}", dest_dir.display());
    }
    if fs::symlink_metadata(dest_dir).is_ok() && !overwrite {
        bail!("Target folder already exists: {}", dest_dir.display());
    }
    if cancel.is_cancelled() {
        return Err(crate::download::Cancelled.into());
    }
    let parent = dest_dir
        .parent()
        .context("Target prefix folder has no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("Cannot create {}", parent.display()))?;

    let staging = sibling_temp_dir(dest_dir, "irori-restore");
    if fs::symlink_metadata(&staging).is_ok() {
        fs_guard::remove_dir_all(&staging)
            .with_context(|| format!("Cannot clean {}", staging.display()))?;
    }
    fs::create_dir_all(&staging).with_context(|| format!("Cannot create {}", staging.display()))?;

    let extract_result = extract_into_staging(archive_path, &staging, cancel, on_progress);
    let manifest = match extract_result {
        Ok(m) => m,
        Err(err) => {
            cleanup_temp_dir(&staging);
            return Err(err);
        }
    };

    if let Some(host) = host {
        repair_restored_prefix(
            &staging,
            &manifest.layout,
            manifest.origin_user.as_deref(),
            host,
        );
    }

    if let Err(err) = swap_into_destination(&staging, dest_dir, overwrite) {
        cleanup_temp_dir(&staging);
        return Err(err);
    }
    Ok(manifest)
}

fn extract_into_staging(
    archive_path: &Path,
    staging: &Path,
    cancel: &CancellationToken,
    on_progress: &mut dyn FnMut(PrefixArchiveProgress),
) -> Result<PrefixManifest> {
    let file = File::open(archive_path)
        .with_context(|| format!("Cannot open {}", archive_path.display()))?;
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))
        .context("This file is not a valid .tar.zst prefix backup")?;
    let mut archive = tar::Archive::new(decoder);

    let mut manifest: Option<PrefixManifest> = None;
    let mut progress = PrefixArchiveProgress::default();
    let mut buf = vec![0u8; COPY_CHUNK_BYTES];

    for entry in archive.entries().context("Cannot read prefix archive")? {
        if cancel.is_cancelled() {
            return Err(crate::download::Cancelled.into());
        }
        let mut entry = entry.context("Corrupt entry in prefix archive")?;
        let raw_path = entry
            .path()
            .context("Invalid path in prefix archive")?
            .into_owned();
        if manifest.is_none() {
            if raw_path == Path::new(LIBRARY_BACKUP_ENTRY) {
                bail!("This file is a library backup archive, not a single Wine prefix backup");
            }
            if raw_path != Path::new(MANIFEST_ENTRY_NAME) {
                bail!("This archive does not start with an Irori prefix backup manifest");
            }
            if entry.size() > MAX_MANIFEST_BYTES {
                bail!("Prefix backup manifest exceeds size limit");
            }
            let mut text = String::new();
            entry
                .take(MAX_MANIFEST_BYTES)
                .read_to_string(&mut text)
                .context("Cannot read prefix backup manifest")?;
            let parsed: PrefixManifest = irori_core::json_store::from_str(&text)
                .context("Invalid prefix backup manifest JSON")?;
            validate_manifest(&parsed)?;
            progress.bytes_total = parsed.payload_bytes;
            manifest = Some(parsed);
            continue;
        }
        if raw_path == Path::new(MANIFEST_ENTRY_NAME) {
            bail!("Duplicate prefix backup manifest in archive");
        }

        let Some(stripped) = raw_path.strip_prefix("prefix").ok() else {
            bail!(
                "Unexpected entry outside prefix/ in archive: {}",
                raw_path.display()
            );
        };
        let Some(rel) = archive_guard::relative_entry_path(stripped) else {
            bail!("Unsafe path in prefix archive: {}", raw_path.display());
        };
        archive_guard::ensure_no_symlinks(staging, &rel)?;

        let target = staging.join(&rel);
        match entry.header().entry_type() {
            tar::EntryType::Directory => {
                fs::create_dir_all(&target)
                    .with_context(|| format!("Cannot create {}", target.display()))?;
            }
            tar::EntryType::Symlink => {
                let link_target = entry
                    .link_name()
                    .context("Cannot read symlink target")?
                    .context("Symlink entry missing target")?
                    .into_owned();
                if let Some(p) = target.parent() {
                    fs::create_dir_all(p)?;
                }
                if archive_guard::check_symlink(staging, &rel, &link_target)? {
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(&link_target, &target).with_context(|| {
                        format!(
                            "Cannot create symlink {} -> {}",
                            target.display(),
                            link_target.display()
                        )
                    })?;
                }
            }
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                if let Some(p) = target.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut out = File::create(&target)
                    .with_context(|| format!("Cannot create {}", target.display()))?;
                loop {
                    if cancel.is_cancelled() {
                        return Err(crate::download::Cancelled.into());
                    }
                    let n = entry.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    let chunk = buf.get(..n).unwrap_or(&[]);
                    out.write_all(chunk)?;
                    progress.bytes_done = progress.bytes_done.saturating_add(n as u64);
                    on_progress(progress);
                }
                #[cfg(unix)]
                if let Ok(mode) = entry.header().mode() {
                    use std::os::unix::fs::PermissionsExt as _;
                    let perms = fs::Permissions::from_mode(mode & 0o0777);
                    if let Err(e) = fs::set_permissions(&target, perms) {
                        tracing::debug!("setting mode on {}: {e}", target.display());
                    }
                }
                progress.files_done = progress.files_done.saturating_add(1);
            }
            other => {
                bail!("Unsupported entry type {:?} in prefix archive", other);
            }
        }
    }

    let manifest =
        manifest.context("This archive does not contain an Irori prefix backup manifest")?;
    on_progress(PrefixArchiveProgress {
        bytes_done: progress.bytes_total.max(progress.bytes_done),
        bytes_total: progress.bytes_total.max(progress.bytes_done),
        files_done: progress.files_done,
    });
    Ok(manifest)
}

fn swap_into_destination(staging: &Path, dest_dir: &Path, overwrite: bool) -> Result<()> {
    if fs::symlink_metadata(dest_dir).is_ok() {
        if !overwrite {
            bail!("Target folder already exists: {}", dest_dir.display());
        }
        let backup_old = sibling_temp_dir(dest_dir, "irori-old");
        if fs::symlink_metadata(&backup_old).is_ok() {
            fs_guard::remove_dir_all(&backup_old)?;
        }
        fs::rename(dest_dir, &backup_old)
            .with_context(|| format!("Cannot replace {}", dest_dir.display()))?;
        if let Err(e) = fs::rename(staging, dest_dir) {
            // Roll back the previous prefix if the final rename fails.
            if let Err(rb) = fs::rename(&backup_old, dest_dir) {
                tracing::error!("rolling back previous prefix {}: {rb}", dest_dir.display());
            }
            return Err(e).with_context(|| format!("Cannot place {}", dest_dir.display()));
        }
        cleanup_temp_dir(&backup_old);
    } else {
        fs::rename(staging, dest_dir)
            .with_context(|| format!("Cannot place {}", dest_dir.display()))?;
    }
    Ok(())
}

fn cleanup_temp_dir(dir: &Path) {
    if fs::symlink_metadata(dir).is_err() {
        return;
    }
    if let Err(e) = fs_guard::remove_dir_all(dir) {
        tracing::warn!("removing temporary prefix folder {}: {e:#}", dir.display());
    }
}

fn sibling_temp_dir(dest: &Path, tag: &str) -> PathBuf {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "prefix".to_string());
    let pid = std::process::id();
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    dest.with_file_name(format!(".{name}.{tag}-{pid}-{seq}"))
}
