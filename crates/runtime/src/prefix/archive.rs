//! Streaming `.tar.zst` backup and restore engine for Wine and Proton prefixes.
//!
//! Layout of a prefix archive:
//! 1. `prefix-backup.json` (first entry, so metadata and game links can be
//!    inspected without decompressing gigabytes of prefix data).
//! 2. `prefix/...` (prefix files and safe internal symlinks; symlinks are never
//!    dereferenced when packing and every extracted path/symlink is validated
//!    through [`irori_core_io::archive_guard`]).

use std::fs::{self, File};
use std::io::{self, BufWriter, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{cmd_spec::CancellationToken, util};
use irori_settings_schema::WineInstallation;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::links::{ExternalSymlinkEntry, scan_external_symlinks};
use super::{PrefixLayout, prefix_layout};

mod unpack;
#[cfg(test)]
pub(crate) use unpack::unpack_prefix_with_host;
pub use unpack::{read_prefix_manifest, unpack_prefix};

/// Marks a `.tar.zst` archive as an Irori Wine/Proton prefix backup.
pub const PREFIX_BACKUP_FORMAT: &str = "irori-prefix-backup";
/// Newest prefix backup manifest layout supported by this version.
pub const PREFIX_BACKUP_VERSION: u32 = 1;
/// Tar entry name for the JSON manifest (always written first).
pub const MANIFEST_ENTRY_NAME: &str = "prefix-backup.json";

pub(super) const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
pub(super) const COPY_CHUNK_BYTES: usize = 256 * 1024;
const MAX_SYSTEM_REG_SCAN_BYTES: usize = 8 * 1024;

/// Options controlling what goes into a prefix backup archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixBackupOptions {
    /// Exclude game install directories located inside the prefix.
    pub skip_install_dirs: bool,
    /// Exclude shader caches, `drive_c/windows/temp`, and user `Temp` folders.
    pub skip_caches: bool,
    /// Zstd compression level (1..=19; default 3).
    pub compression_level: i32,
}

impl Default for PrefixBackupOptions {
    fn default() -> Self {
        Self {
            skip_install_dirs: true,
            skip_caches: true,
            compression_level: 3,
        }
    }
}

/// One game linked to the prefix at backup time, with its sparse overrides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixManifestGame {
    /// `GameId::key()`.
    pub game_id: String,
    pub title: String,
    pub settings: Map<String, Value>,
}

/// Metadata stored in `prefix-backup.json` inside every prefix backup archive.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrefixManifest {
    pub format: String,
    pub version: u32,
    /// RFC 3339 creation timestamp.
    pub created: String,
    pub irori_version: String,
    /// `"flat"`, `"flat-umu"`, or `"proton"`.
    pub layout: String,
    /// `"win64"` or `"win32"`, parsed from `system.reg`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    pub original_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_home: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wine_version: Option<WineInstallation>,
    pub uses_umu: bool,
    pub games: Vec<PrefixManifestGame>,
    pub skipped_install_dirs: Vec<String>,
    pub skipped_caches: bool,
    /// Uncompressed payload bytes included in this archive.
    pub payload_bytes: u64,
    /// Optional managed prefix display name (when registered in `prefixes.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix_name: Option<String>,
    /// Optional prefix-level settings overrides saved in `prefixes.json`.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub prefix_settings: Map<String, Value>,
    /// User-created external symlinks recorded by path/target only (never packed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_symlinks: Vec<ExternalSymlinkEntry>,
}

/// Size breakdown of a prefix prior to archiving.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrefixBackupEstimate {
    pub total_bytes: u64,
    pub install_dirs_bytes: u64,
    pub caches_bytes: u64,
    pub file_count: u64,
    pub install_dirs: Vec<PathBuf>,
}

impl PrefixBackupEstimate {
    /// Estimated uncompressed bytes that will be archived under `opts`.
    pub fn estimated_bytes(&self, opts: &PrefixBackupOptions) -> u64 {
        let mut bytes = self.total_bytes;
        if opts.skip_install_dirs {
            bytes = bytes.saturating_sub(self.install_dirs_bytes);
        }
        if opts.skip_caches {
            bytes = bytes.saturating_sub(self.caches_bytes);
        }
        bytes
    }
}

/// Progress snapshot emitted while packing or unpacking a prefix archive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrefixArchiveProgress {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: u64,
}

/// Detect the layout tag (`"flat"`, `"flat-umu"`, or `"proton"`) of `prefix`.
pub fn prefix_layout_tag(prefix: &Path) -> &'static str {
    match prefix_layout(prefix) {
        PrefixLayout::Proton => "proton",
        PrefixLayout::Flat { pfx_link: true } => "flat-umu",
        PrefixLayout::Flat { pfx_link: false } | PrefixLayout::Empty => "flat",
    }
}

/// Read `#arch=win64` or `#arch=win32` from the prefix's `system.reg`.
pub fn detect_prefix_arch(prefix: &Path) -> Option<String> {
    let reg = [prefix.join("system.reg"), prefix.join("pfx/system.reg")]
        .into_iter()
        .find(|p| p.is_file())?;
    let mut file = File::open(reg).ok()?;
    let mut buf = vec![0u8; MAX_SYSTEM_REG_SCAN_BYTES];
    let n = file.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(buf.get(..n)?);
    for line in head.lines().take(20) {
        if let Some(arch) = line.trim().strip_prefix("#arch=") {
            let clean = arch.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// Whether `rel` (relative to the prefix root) is a disposable cache file or
/// temporary folder inside the prefix.
pub fn is_cache_rel_path(rel: &Path) -> bool {
    if let Some(name) = rel.file_name().and_then(|n| n.to_str())
        && is_shader_cache_name(name)
    {
        return true;
    }
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    let tail = if parts.first().map(String::as_str) == Some("pfx") {
        parts.get(1..).unwrap_or(&[])
    } else {
        parts.as_slice()
    };
    if tail.first().map(String::as_str) != Some("drive_c") {
        return false;
    }
    let under_c = tail.get(1..).unwrap_or(&[]);
    // `drive_c/windows/temp/<child>...` (preserve the `temp` folder itself).
    if under_c.len() >= 3
        && under_c.first().map(String::as_str) == Some("windows")
        && under_c.get(1).map(String::as_str) == Some("temp")
    {
        return true;
    }
    // `drive_c/users/<user>/temp/<child>...` or `drive_c/users/<user>/appdata/local/temp/<child>...`
    if under_c.first().map(String::as_str) == Some("users") && under_c.len() >= 4 {
        if under_c.get(2).map(String::as_str) == Some("temp") {
            return true;
        }
        if under_c.len() >= 6
            && under_c.get(2).map(String::as_str) == Some("appdata")
            && under_c.get(3).map(String::as_str) == Some("local")
            && under_c.get(4).map(String::as_str) == Some("temp")
        {
            return true;
        }
    }
    false
}

fn is_shader_cache_name(name: &str) -> bool {
    name.ends_with(".dxvk-cache")
        || name == "vkd3d-proton.cache"
        || name == "vkd3d-proton.cache.write"
}

fn normalize_excluded_install_dirs(prefix: &Path, install_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let canon_prefix = fs::canonicalize(prefix).unwrap_or_else(|_| prefix.to_path_buf());
    let mut rels = Vec::new();
    for dir in install_dirs {
        let canon_dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        if let Ok(rel) = canon_dir.strip_prefix(&canon_prefix)
            && !rel.as_os_str().is_empty()
        {
            rels.push(rel.to_path_buf());
        }
    }
    rels.sort();
    rels.dedup();
    rels
}

fn is_under_any(rel: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| rel.starts_with(root))
}

/// Measure a prefix's size breakdown without following symlinks. Blocking.
pub fn estimate_prefix_backup(
    prefix: &Path,
    install_dirs: &[PathBuf],
) -> Result<PrefixBackupEstimate> {
    if !prefix.is_dir() {
        bail!("Prefix folder not found: {}", prefix.display());
    }
    let excluded_rels = normalize_excluded_install_dirs(prefix, install_dirs);
    let mut est = PrefixBackupEstimate {
        install_dirs: excluded_rels.iter().map(|r| prefix.join(r)).collect(),
        ..Default::default()
    };
    let mut stack = vec![PathBuf::new()];
    while let Some(rel_dir) = stack.pop() {
        let abs_dir = if rel_dir.as_os_str().is_empty() {
            prefix.to_path_buf()
        } else {
            prefix.join(&rel_dir)
        };
        let Ok(entries) = fs::read_dir(&abs_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let rel = if rel_dir.as_os_str().is_empty() {
                PathBuf::from(entry.file_name())
            } else {
                rel_dir.join(entry.file_name())
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(rel);
            } else if meta.is_file() {
                let len = meta.len();
                est.total_bytes = est.total_bytes.saturating_add(len);
                est.file_count = est.file_count.saturating_add(1);
                if is_under_any(&rel, &excluded_rels) {
                    est.install_dirs_bytes = est.install_dirs_bytes.saturating_add(len);
                } else if is_cache_rel_path(&rel) {
                    est.caches_bytes = est.caches_bytes.saturating_add(len);
                }
            }
        }
    }
    Ok(est)
}

/// Pack `prefix` into a `.tar.zst` archive at `dest_archive`, writing
/// `manifest` as the first entry. Blocking and cancellable.
pub fn pack_prefix(
    prefix: &Path,
    dest_archive: &Path,
    manifest: &PrefixManifest,
    install_dirs: &[PathBuf],
    opts: &PrefixBackupOptions,
    cancel: &CancellationToken,
    on_progress: &mut dyn FnMut(PrefixArchiveProgress),
) -> Result<u64> {
    if !prefix.is_dir() {
        bail!("Prefix folder not found: {}", prefix.display());
    }
    if cancel.is_cancelled() {
        return Err(crate::download::Cancelled.into());
    }
    let excluded_rels = if opts.skip_install_dirs {
        normalize_excluded_install_dirs(prefix, install_dirs)
    } else {
        Vec::new()
    };
    let bytes_total = estimate_included_bytes(prefix, &excluded_rels, opts.skip_caches, cancel)?;

    let mut final_manifest = manifest.clone();
    final_manifest.format = PREFIX_BACKUP_FORMAT.into();
    final_manifest.version = PREFIX_BACKUP_VERSION;
    if final_manifest.created.is_empty() {
        final_manifest.created = util::now_rfc3339();
    }
    final_manifest.payload_bytes = bytes_total;
    final_manifest.skipped_caches = opts.skip_caches;
    final_manifest.skipped_install_dirs = excluded_rels
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    if final_manifest.external_symlinks.is_empty() {
        final_manifest.external_symlinks = scan_external_symlinks(prefix)
            .into_iter()
            .map(|l| ExternalSymlinkEntry {
                rel_path: l.rel_path,
                target: l.target.display().to_string(),
            })
            .collect();
    }

    if let Some(parent) = dest_archive.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create {}", parent.display()))?;
    }
    let partial = partial_archive_path(dest_archive);
    let result = write_prefix_archive(
        &PackWriteArgs {
            prefix,
            partial: &partial,
            manifest: &final_manifest,
            excluded_rels: &excluded_rels,
            opts,
            bytes_total,
            cancel,
        },
        on_progress,
    );
    match result {
        Ok(written_bytes) => {
            fs::rename(&partial, dest_archive)
                .with_context(|| format!("Cannot finalize {}", dest_archive.display()))?;
            Ok(written_bytes)
        }
        Err(err) => {
            if let Err(rm_err) = fs::remove_file(&partial)
                && rm_err.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!("removing partial archive {}: {rm_err}", partial.display());
            }
            Err(err)
        }
    }
}

fn estimate_included_bytes(
    prefix: &Path,
    excluded_rels: &[PathBuf],
    skip_caches: bool,
    cancel: &CancellationToken,
) -> Result<u64> {
    let mut total = 0u64;
    let mut stack = vec![PathBuf::new()];
    while let Some(rel_dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(crate::download::Cancelled.into());
        }
        let abs_dir = if rel_dir.as_os_str().is_empty() {
            prefix.to_path_buf()
        } else {
            prefix.join(&rel_dir)
        };
        let Ok(entries) = fs::read_dir(&abs_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if cancel.is_cancelled() {
                return Err(crate::download::Cancelled.into());
            }
            let rel = if rel_dir.as_os_str().is_empty() {
                PathBuf::from(entry.file_name())
            } else {
                rel_dir.join(entry.file_name())
            };
            if is_under_any(&rel, excluded_rels) || (skip_caches && is_cache_rel_path(&rel)) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(rel);
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Ok(total)
}

struct PackWriteArgs<'a> {
    prefix: &'a Path,
    partial: &'a Path,
    manifest: &'a PrefixManifest,
    excluded_rels: &'a [PathBuf],
    opts: &'a PrefixBackupOptions,
    bytes_total: u64,
    cancel: &'a CancellationToken,
}

fn write_prefix_archive(
    args: &PackWriteArgs<'_>,
    on_progress: &mut dyn FnMut(PrefixArchiveProgress),
) -> Result<u64> {
    let PackWriteArgs {
        prefix,
        partial,
        manifest,
        excluded_rels,
        opts,
        bytes_total,
        cancel,
    } = *args;
    let file =
        File::create(partial).with_context(|| format!("Cannot create {}", partial.display()))?;
    let level = opts.compression_level.clamp(1, 19);
    let encoder = zstd::stream::write::Encoder::new(BufWriter::new(file), level)
        .context("Cannot initialize zstd encoder")?;
    let mut tar = tar::Builder::new(encoder);
    tar.follow_symlinks(false);

    // 1. Write `prefix-backup.json` first for instant preview inspection.
    let manifest_bytes = serde_json::to_vec_pretty(manifest)?;
    let mut header = tar::Header::new_gnu();
    header.set_size(manifest_bytes.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, MANIFEST_ENTRY_NAME, manifest_bytes.as_slice())
        .context("Cannot write prefix manifest")?;

    // 2. Walk the prefix deterministically without following symlinks.
    let mut progress = PrefixArchiveProgress {
        bytes_done: 0,
        bytes_total,
        files_done: 0,
    };
    let mut stack = vec![PathBuf::new()];

    while let Some(rel_dir) = stack.pop() {
        if cancel.is_cancelled() {
            return Err(crate::download::Cancelled.into());
        }
        let abs_dir = if rel_dir.as_os_str().is_empty() {
            prefix.to_path_buf()
        } else {
            prefix.join(&rel_dir)
        };
        let mut children: Vec<fs::DirEntry> = fs::read_dir(&abs_dir)
            .with_context(|| format!("Cannot read {}", abs_dir.display()))?
            .flatten()
            .collect();
        children.sort_by_key(|e| e.file_name());

        // Push subdirectories in reverse order so the stack pops alphabetically.
        let mut subdirs = Vec::new();
        for entry in children {
            if cancel.is_cancelled() {
                return Err(crate::download::Cancelled.into());
            }
            let rel = if rel_dir.as_os_str().is_empty() {
                PathBuf::from(entry.file_name())
            } else {
                rel_dir.join(entry.file_name())
            };
            if is_under_any(&rel, excluded_rels) || (opts.skip_caches && is_cache_rel_path(&rel)) {
                continue;
            }
            let abs = entry.path();
            let meta = match fs::symlink_metadata(&abs) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!("skipping unreadable entry {}: {e}", abs.display());
                    continue;
                }
            };
            let tar_path = Path::new("prefix").join(&rel);
            if meta.file_type().is_symlink() {
                let Ok(link_target) = fs::read_link(&abs) else {
                    continue;
                };
                if is_safe_internal_symlink(&rel, &link_target) {
                    let mut h = tar::Header::new_gnu();
                    h.set_entry_type(tar::EntryType::Symlink);
                    h.set_size(0);
                    h.set_mode(0o777);
                    tar.append_link(&mut h, &tar_path, &link_target)
                        .with_context(|| format!("Cannot archive symlink {}", rel.display()))?;
                }
            } else if meta.is_dir() {
                let mut h = tar::Header::new_gnu();
                h.set_entry_type(tar::EntryType::Directory);
                h.set_size(0);
                h.set_mode(file_mode(&meta, 0o755));
                tar.append_data(&mut h, &tar_path, io::empty())
                    .with_context(|| format!("Cannot archive folder {}", rel.display()))?;
                subdirs.push(rel);
            } else if meta.is_file() {
                append_regular_file(
                    &mut tar,
                    &abs,
                    &tar_path,
                    &meta,
                    cancel,
                    &mut progress,
                    on_progress,
                )?;
            }
        }
        for sub in subdirs.into_iter().rev() {
            stack.push(sub);
        }
    }

    let encoder = tar.into_inner().context("Cannot finish tar stream")?;
    let mut writer = encoder.finish().context("Cannot finish zstd stream")?;
    writer.flush().context("Cannot flush archive file")?;
    let archive_size = fs::metadata(partial).map_or(0, |m| m.len());
    on_progress(PrefixArchiveProgress {
        bytes_done: progress.bytes_total,
        bytes_total: progress.bytes_total,
        files_done: progress.files_done,
    });
    Ok(archive_size)
}

fn append_regular_file<W: io::Write>(
    tar: &mut tar::Builder<W>,
    abs: &Path,
    tar_path: &Path,
    meta: &fs::Metadata,
    cancel: &CancellationToken,
    progress: &mut PrefixArchiveProgress,
    on_progress: &mut dyn FnMut(PrefixArchiveProgress),
) -> Result<()> {
    let mut reader = CancellableFileReader {
        file: File::open(abs).with_context(|| format!("Cannot open {}", abs.display()))?,
        cancel,
        progress,
        on_progress,
        remaining: meta.len(),
        pending_report: 0,
    };
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Regular);
    h.set_size(meta.len());
    h.set_mode(file_mode(meta, 0o644));
    if let Ok(mtime) = meta.modified().and_then(|t| {
        t.duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)
    }) {
        h.set_mtime(mtime.as_secs());
    }
    tar.append_data(&mut h, tar_path, &mut reader)
        .map_err(|e| {
            if cancel.is_cancelled() {
                anyhow::Error::new(crate::download::Cancelled)
            } else {
                anyhow::Error::new(e).context(format!("Cannot archive {}", abs.display()))
            }
        })?;
    progress.files_done = progress.files_done.saturating_add(1);
    Ok(())
}

struct CancellableFileReader<'a> {
    file: File,
    cancel: &'a CancellationToken,
    progress: &'a mut PrefixArchiveProgress,
    on_progress: &'a mut dyn FnMut(PrefixArchiveProgress),
    remaining: u64,
    pending_report: u64,
}

impl io::Read for CancellableFileReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        if self.remaining == 0 {
            if self.pending_report > 0 {
                self.pending_report = 0;
                (self.on_progress)(*self.progress);
            }
            return Ok(0);
        }
        let max_len = (buf.len() as u64).min(self.remaining) as usize;
        let n = match buf.get_mut(..max_len) {
            Some(slice) => self.file.read(slice)?,
            None => self.file.read(buf)?,
        };
        let n64 = n as u64;
        self.remaining = self.remaining.saturating_sub(n64);
        self.progress.bytes_done = self.progress.bytes_done.saturating_add(n64);
        self.pending_report = self.pending_report.saturating_add(n64);
        if n == 0 || self.remaining == 0 || self.pending_report >= COPY_CHUNK_BYTES as u64 {
            self.pending_report = 0;
            (self.on_progress)(*self.progress);
        }
        Ok(n)
    }
}

/// True when `target` is a relative symlink that stays within the prefix root
/// when resolved from `rel`'s parent directory.
fn is_safe_internal_symlink(rel: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }
    let mut depth: isize = rel
        .parent()
        .map(|p| {
            p.components()
                .filter(|c| matches!(c, Component::Normal(_)))
                .count() as isize
        })
        .unwrap_or(0);
    for comp in target.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(_) => depth += 1,
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

fn partial_archive_path(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "prefix.tar.zst".to_string());
    dest.with_file_name(format!(".{name}.irori-part"))
}

#[cfg(unix)]
fn file_mode(meta: &fs::Metadata, fallback: u32) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = meta.permissions().mode() & 0o0777;
    if mode == 0 { fallback } else { mode }
}

#[cfg(not(unix))]
fn file_mode(_meta: &fs::Metadata, fallback: u32) -> u32 {
    fallback
}

#[cfg(test)]
mod tests;
