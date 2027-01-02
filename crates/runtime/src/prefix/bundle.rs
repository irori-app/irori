//! Dual-format `.tar.zst` library backup bundle reader and writer.
//!
//! Layout of a library backup bundle (used only when "Include Wine prefixes"
//! is enabled; otherwise library backups remain plain `.json`):
//! 1. `backup.json` (first entry, so `Backend::read_backup` reads metadata
//!    without decompressing prefix payloads).
//! 2. `prefixes/<slug>.tar.zst` (each packed by [`super::archive::pack_prefix`]
//!    and restored through [`super::archive::unpack_prefix`]).

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core_io::archive_guard;

use super::archive::{MANIFEST_ENTRY_NAME, unpack_prefix};
use super::wineserver::is_prefix_active;

static BUNDLE_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Result of extracting bundled Wine prefixes from a library backup `.tar.zst`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BundleExtractResult {
    pub restored: usize,
    pub skipped_active: Vec<PathBuf>,
}

/// Standard zstd frame magic number (`0xFD2FB528` little-endian).
pub const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
/// First entry inside every `.tar.zst` library backup bundle.
pub const LIBRARY_BACKUP_ENTRY: &str = "backup.json";

const MAX_BACKUP_JSON_BYTES: u64 = 32 * 1024 * 1024;
const COPY_BUF_BYTES: usize = 256 * 1024;

/// Return `true` when `path` starts with the zstd magic header. Blocking.
pub fn is_zstd_archive(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && magic == ZSTD_MAGIC
}

/// Read only `backup.json` from a `.tar.zst` library backup bundle without
/// touching any bundled prefix archives. Inspects only the first entry so a
/// mismatched `.tar.zst` fails immediately without decompressing gigabytes.
/// Blocking.
pub fn read_bundle_json(bundle_path: &Path) -> Result<String> {
    let file = File::open(bundle_path)
        .with_context(|| format!("Cannot open {}", bundle_path.display()))?;
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))
        .context("This file is not a valid Irori backup archive")?;
    let mut archive = tar::Archive::new(decoder);
    let mut entries = archive.entries().context("Cannot read backup archive")?;
    let Some(first) = entries.next() else {
        bail!("This backup archive is empty");
    };
    let entry = first.context("Corrupt entry in backup archive")?;
    let path = entry.path().context("Invalid path in backup archive")?;
    if path == Path::new(MANIFEST_ENTRY_NAME) {
        bail!("This file is a single Wine prefix backup, not a library backup");
    }
    if path != Path::new(LIBRARY_BACKUP_ENTRY) {
        bail!("This archive does not start with an Irori backup.json manifest");
    }
    if entry.size() > MAX_BACKUP_JSON_BYTES {
        bail!("Backup manifest exceeds size limit");
    }
    let mut text = String::new();
    entry
        .take(MAX_BACKUP_JSON_BYTES)
        .read_to_string(&mut text)
        .context("Cannot read backup.json from archive")?;
    Ok(text)
}

/// Write `backup.json` followed by pre-packed prefix `.tar.zst` files into a
/// single `.tar.zst` bundle at `dest_path`, atomically via `.irori-part`.
/// Blocking and cancellable.
pub fn write_library_bundle(
    dest_path: &Path,
    backup_json: &[u8],
    prefix_archives: &[(String, PathBuf)],
    cancel: &CancellationToken,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(crate::download::Cancelled.into());
    }
    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create {}", parent.display()))?;
    }
    let partial = partial_bundle_path(dest_path);
    let write_res = write_bundle_inner(&partial, backup_json, prefix_archives, cancel, on_progress);
    match write_res {
        Ok(()) => {
            fs::rename(&partial, dest_path)
                .with_context(|| format!("Cannot finalize {}", dest_path.display()))?;
            Ok(())
        }
        Err(err) => {
            if let Err(rm_err) = fs::remove_file(&partial)
                && rm_err.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!("removing partial bundle {}: {rm_err}", partial.display());
            }
            Err(err)
        }
    }
}

fn write_bundle_inner(
    partial: &Path,
    backup_json: &[u8],
    prefix_archives: &[(String, PathBuf)],
    cancel: &CancellationToken,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let total_bytes: u64 = (backup_json.len() as u64).saturating_add(
        prefix_archives
            .iter()
            .filter_map(|(_, p)| fs::metadata(p).ok().map(|m| m.len()))
            .sum::<u64>(),
    );
    let file =
        File::create(partial).with_context(|| format!("Cannot create {}", partial.display()))?;
    // Outer level 1 is fast because inner prefix archives are already zstd-compressed.
    let encoder = zstd::stream::write::Encoder::new(BufWriter::new(file), 1)
        .context("Cannot initialize zstd encoder")?;
    let mut tar = tar::Builder::new(encoder);

    let mut header = tar::Header::new_gnu();
    header.set_size(backup_json.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, LIBRARY_BACKUP_ENTRY, backup_json)
        .context("Cannot write backup.json")?;
    let mut done = backup_json.len() as u64;
    on_progress(done, total_bytes);

    for (entry_name, src_path) in prefix_archives {
        if cancel.is_cancelled() {
            return Err(crate::download::Cancelled.into());
        }
        let meta = fs::metadata(src_path)
            .with_context(|| format!("Cannot stat {}", src_path.display()))?;
        let mut reader = BundleCopyReader {
            file: File::open(src_path)
                .with_context(|| format!("Cannot open {}", src_path.display()))?,
            cancel,
            done: &mut done,
            total: total_bytes,
            pending_report: 0,
            on_progress,
        };
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Regular);
        h.set_size(meta.len());
        h.set_mode(0o644);
        tar.append_data(&mut h, entry_name, &mut reader)
            .map_err(|e| {
                if cancel.is_cancelled() {
                    anyhow::Error::new(crate::download::Cancelled)
                } else {
                    anyhow::Error::new(e).context(format!("Cannot bundle {entry_name}"))
                }
            })?;
    }

    let encoder = tar.into_inner().context("Cannot finish bundle tar")?;
    let mut writer = encoder.finish().context("Cannot finish bundle zstd")?;
    writer.flush().context("Cannot flush bundle file")?;
    on_progress(total_bytes, total_bytes);
    Ok(())
}

struct BundleCopyReader<'a> {
    file: File,
    cancel: &'a CancellationToken,
    done: &'a mut u64,
    total: u64,
    pending_report: u64,
    on_progress: &'a mut dyn FnMut(u64, u64),
}

impl io::Read for BundleCopyReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = self.file.read(buf)?;
        let n64 = n as u64;
        *self.done = self.done.saturating_add(n64);
        self.pending_report = self.pending_report.saturating_add(n64);
        if n == 0 || self.pending_report >= COPY_BUF_BYTES as u64 {
            self.pending_report = 0;
            (self.on_progress)(*self.done, self.total);
        }
        Ok(n)
    }
}

/// Extract and restore bundled prefix archives from `bundle_path` matching
/// `targets` (`(archive_entry, dest_prefix_dir)`). Each prefix goes through
/// [`unpack_prefix`] (`archive_guard` + post-restore repair). Blocking.
pub fn extract_bundle_prefixes(
    bundle_path: &Path,
    targets: &[(String, PathBuf)],
    cancel: &CancellationToken,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<BundleExtractResult> {
    if targets.is_empty() {
        return Ok(BundleExtractResult::default());
    }
    let file = File::open(bundle_path)
        .with_context(|| format!("Cannot open {}", bundle_path.display()))?;
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))
        .context("This file is not a valid Irori backup archive")?;
    let mut archive = tar::Archive::new(decoder);
    let mut buf = vec![0u8; COPY_BUF_BYTES];
    let mut result = BundleExtractResult::default();
    let mut seen: HashSet<String> = HashSet::new();
    let total_targets = targets.len() as u64;
    let pid = std::process::id();

    for entry in archive.entries().context("Cannot read backup archive")? {
        if cancel.is_cancelled() {
            return Err(crate::download::Cancelled.into());
        }
        let mut entry = entry.context("Corrupt entry in backup archive")?;
        let raw_path = entry
            .path()
            .context("Invalid path in backup archive")?
            .into_owned();
        let Some(rel) = archive_guard::relative_entry_path(&raw_path) else {
            continue;
        };
        let key = rel.to_string_lossy().replace('\\', "/");
        if seen.contains(&key) {
            continue;
        }
        let Some((_, dest_dir)) = targets.iter().find(|(name, _)| *name == key) else {
            continue;
        };
        seen.insert(key);
        if dest_dir.is_dir() && is_prefix_active(dest_dir) {
            tracing::warn!(
                "skipping restore of active prefix {}: wineserver is running",
                dest_dir.display()
            );
            result.skipped_active.push(dest_dir.clone());
            continue;
        }
        let Some(parent) = dest_dir.parent() else {
            continue;
        };
        fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create {}", parent.display()))?;
        let seq = BUNDLE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_archive = parent.join(format!(".irori-bundle-pfx-{pid}-{seq}.tar.zst"));
        let copy_res = copy_entry_to_file(&mut entry, &tmp_archive, &mut buf, cancel);
        if let Err(err) = copy_res {
            if let Err(rm) = fs::remove_file(&tmp_archive)
                && rm.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!("removing temp prefix archive: {rm}");
            }
            return Err(err);
        }
        let unpack_res = unpack_prefix(&tmp_archive, dest_dir, true, cancel, &mut |_| {});
        if let Err(rm) = fs::remove_file(&tmp_archive)
            && rm.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("removing temp prefix archive: {rm}");
        }
        unpack_res.with_context(|| format!("Cannot restore prefix into {}", dest_dir.display()))?;
        result.restored += 1;
        on_progress(result.restored as u64, total_targets);
    }

    Ok(result)
}

fn copy_entry_to_file<R: io::Read>(
    entry: &mut R,
    dest: &Path,
    buf: &mut [u8],
    cancel: &CancellationToken,
) -> Result<()> {
    let mut out =
        File::create(dest).with_context(|| format!("Cannot create {}", dest.display()))?;
    loop {
        if cancel.is_cancelled() {
            return Err(crate::download::Cancelled.into());
        }
        let n = entry.read(buf)?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).unwrap_or(&[]);
        out.write_all(chunk)?;
    }
    out.flush()?;
    Ok(())
}

fn partial_bundle_path(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup.tar.zst".to_string());
    dest.with_file_name(format!(".{name}.irori-part"))
}
