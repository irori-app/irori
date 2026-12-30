//! Unified, `archive_guard`-enforced archive extraction shared across Irori's
//! runtime, domain, and store crates.
//!
//! Supports `.zip`, `.tar` (plain, gzip, bzip2, xz, lzma, zstd), `.7z`, single
//! `.gz` files, and macOS `.dmg` disk images. All blocking extractors must be
//! invoked via `irori_core::task::spawn_blocking`; only [`unpack_dmg`] is async.

mod dmg;
mod sevenz;
mod single;
mod tar;
mod zip;

#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard;
use tokio_util::sync::CancellationToken;

pub use dmg::{DmgCopyMode, DmgOptions, unpack_dmg};
pub use sevenz::mark_programs_executable;
pub use single::{
    extract_single_entry, extract_tar_entries_filtered, extract_zip_entries_filtered,
    read_zip_entries_in_memory, read_zip_entry_in_memory,
};
pub use tar::{decompress_reader, extract_tar_reader, gunzip_file};
pub use zip::{zip_has_entry_prefix, zip_uncompressed_size, zip_uniform_prefix_ci};

/// Chunk size used for cancellable bounded archive writes.
pub(crate) const COPY_BUF_BYTES: usize = 64 * 1024;

/// Longest target of a symbolic link in a zip archive.
pub(crate) const MAX_LINK_TARGET: u64 = 4096;

/// Minimum unpacked byte allowance for small highly compressible 7-Zip archives.
pub const MIN_SEVENZ_LIMIT_BYTES: u64 = 256 << 20;

/// Maximum expansion multiplier relative to compressed 7-Zip archive size.
pub const MAX_SEVENZ_EXPANSION_RATIO: u64 = 100;

/// Absolute unpacked size ceiling for a single 7-Zip archive (512 GiB).
pub const MAX_SEVENZ_TOTAL_BYTES: u64 = 512 << 30;

/// Compression codec for tar streams and single compressed files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None,
    Gzip,
    Bzip2,
    Xz,
    Lzma,
    Zstd,
}

/// Supported archive container formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar(Compression),
    SevenZip,
    Gzip,
    Dmg,
}

/// Outcome of a cancellable extraction (mirrors [`crate::Finished`] and
/// [`crate::Verified`] without coupling Layer 1 to `irori_runtime::Cancelled`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractOutcome {
    Done,
    Cancelled,
}

impl ExtractOutcome {
    pub fn is_done(self) -> bool {
        matches!(self, Self::Done)
    }

    pub fn is_cancelled(self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

/// How symbolic links inside an archive are handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SymlinkPolicy {
    /// Validate every target via `archive_guard::check_symlink` and recreate
    /// on Unix (and on Windows for tar entries; no-op on Windows for zip).
    #[default]
    AllowInside,
    /// Validate and recreate on Unix; bail on non-Unix when a zip contains a
    /// Unix symlink.
    AllowInsideUnixOnly,
    /// Silently skip symlink entries.
    Skip,
    /// Fail extraction if the archive contains any symlink.
    Reject,
}

/// How entries with absolute, `..`, or drive-prefixed paths are handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnsafePathPolicy {
    /// Abort extraction with an error.
    #[default]
    Fail,
    /// Log a warning and skip the entry.
    SkipAndWarn,
}

/// Resource bounds enforced while extracting untrusted archives.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExtractLimits {
    /// Maximum number of entries allowed.
    pub max_entries: Option<usize>,
    /// Maximum total unpacked bytes across all entries.
    pub max_bytes: Option<u64>,
    /// Maximum unpacked-to-compressed expansion ratio (clamped by `min_limit_bytes`).
    pub max_expansion_ratio: Option<u64>,
    /// Floor for ratio-based limits so small highly compressible archives succeed.
    pub min_limit_bytes: u64,
}

impl ExtractLimits {
    /// Default 7-Zip expansion cap: `clamp(archive_bytes * 100, 256 MiB, 512 GiB)`.
    pub fn seven_zip_default(archive_bytes: u64) -> Self {
        let cap = archive_bytes
            .saturating_mul(MAX_SEVENZ_EXPANSION_RATIO)
            .clamp(MIN_SEVENZ_LIMIT_BYTES, MAX_SEVENZ_TOTAL_BYTES);
        Self {
            max_entries: None,
            max_bytes: Some(cap),
            max_expansion_ratio: Some(MAX_SEVENZ_EXPANSION_RATIO),
            min_limit_bytes: MIN_SEVENZ_LIMIT_BYTES,
        }
    }

    /// Resolve effective byte cap given an optional compressed archive size.
    pub(crate) fn effective_max_bytes(&self, archive_bytes: Option<u64>) -> Option<u64> {
        let ratio_cap = self.max_expansion_ratio.and_then(|ratio| {
            let size = archive_bytes?;
            Some(
                size.saturating_mul(ratio)
                    .clamp(self.min_limit_bytes, MAX_SEVENZ_TOTAL_BYTES),
            )
        });
        match (self.max_bytes, ratio_cap) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }
}

/// Progress callback invoked with `(bytes_done, bytes_total)`.
pub type ExtractProgress<'a> = &'a mut dyn FnMut(u64, u64);

/// Options controlling archive extraction behavior.
pub struct ExtractOptions<'a> {
    /// Drop the first `N` path components of every entry (`tar --strip-components`).
    pub strip_components: usize,
    /// Only extract entries under this relative prefix, stripping it.
    pub strip_prefix: Option<&'a str>,
    /// Match `strip_prefix`'s first component ASCII case-insensitively.
    pub strip_prefix_case_insensitive: bool,
    /// Normalize Windows `\` separators in entry names to `/` before validation.
    pub normalize_backslashes: bool,
    pub symlinks: SymlinkPolicy,
    pub unsafe_paths: UnsafePathPolicy,
    /// Optional predicate for known safe-to-skip external links (such as
    /// `files/share/mesa/drirc.d/99-system.conf -> /etc/drirc`). Returning
    /// `true` skips the symlink with a warning instead of failing.
    pub skip_symlink: Option<fn(rel: &Path, target: &Path) -> bool>,
    /// Fail when a tar archive produces zero extracted files.
    pub require_non_empty: bool,
    /// After unpacking a `.7z` archive, mark ELF, Mach-O, `#!`, `.sh`, and
    /// `.AppImage` files executable up to depth 4 (skipping shared libraries).
    pub mark_7z_executables: bool,
    /// Normalize Unix permissions to `(mode & 0o777) | 0o600` (clears setuid/setgid).
    pub normalize_unix_modes: bool,
    /// Report uncompressed bytes instead of compressed bytes for zip progress.
    pub zip_progress_uncompressed: bool,
    pub limits: ExtractLimits,
    pub progress: Option<ExtractProgress<'a>>,
}

impl Default for ExtractOptions<'_> {
    fn default() -> Self {
        Self {
            strip_components: 0,
            strip_prefix: None,
            strip_prefix_case_insensitive: false,
            normalize_backslashes: false,
            symlinks: SymlinkPolicy::AllowInside,
            unsafe_paths: UnsafePathPolicy::Fail,
            skip_symlink: None,
            require_non_empty: false,
            mark_7z_executables: false,
            normalize_unix_modes: true,
            zip_progress_uncompressed: false,
            limits: ExtractLimits::default(),
            progress: None,
        }
    }
}

/// Sniff compression codec from the first bytes of a stream (up to 6 bytes).
pub fn detect_compression(header: &[u8]) -> Compression {
    if header.starts_with(&[0x1f, 0x8b]) {
        Compression::Gzip
    } else if header.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        Compression::Xz
    } else if header.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Compression::Zstd
    } else if header.starts_with(b"BZh") {
        Compression::Bzip2
    } else {
        Compression::None
    }
}

/// Classify an archive by filename extension (case-insensitive).
pub fn classify_name(name: &str) -> Option<ArchiveFormat> {
    let lower = name.to_ascii_lowercase();
    let ends = |exts: &[&str]| exts.iter().any(|e| lower.ends_with(e));
    if ends(&[".zip"]) {
        Some(ArchiveFormat::Zip)
    } else if ends(&[".7z"]) {
        Some(ArchiveFormat::SevenZip)
    } else if ends(&[".tar.gz", ".tgz"]) {
        Some(ArchiveFormat::Tar(Compression::Gzip))
    } else if ends(&[".tar.xz", ".txz"]) {
        Some(ArchiveFormat::Tar(Compression::Xz))
    } else if ends(&[".tar.zst", ".tzst"]) {
        Some(ArchiveFormat::Tar(Compression::Zstd))
    } else if ends(&[".tar.bz2", ".tbz2", ".tbz"]) {
        Some(ArchiveFormat::Tar(Compression::Bzip2))
    } else if ends(&[".tar.lzma", ".tlz"]) {
        Some(ArchiveFormat::Tar(Compression::Lzma))
    } else if ends(&[".tar"]) {
        Some(ArchiveFormat::Tar(Compression::None))
    } else if ends(&[".dmg"]) {
        Some(ArchiveFormat::Dmg)
    } else if ends(&[".gz"]) {
        Some(ArchiveFormat::Gzip)
    } else {
        None
    }
}

/// Classify an archive on disk by magic bytes first, then filename extension.
pub fn detect_format(path: &Path) -> io::Result<Option<ArchiveFormat>> {
    let mut header = [0u8; 512];
    let n = File::open(path)?.read(&mut header)?;
    let head = header.get(..n).unwrap_or_default();
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Ok(Some(ArchiveFormat::Zip));
    }
    if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Ok(Some(ArchiveFormat::SevenZip));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext_kind = classify_name(&name);
    if matches!(ext_kind, Some(ArchiveFormat::Tar(_))) {
        let sniffed = detect_compression(head);
        let compression = match (sniffed, ext_kind) {
            (Compression::None, Some(ArchiveFormat::Tar(c))) => c,
            (c, _) => c,
        };
        return Ok(Some(ArchiveFormat::Tar(compression)));
    }
    if head.get(257..262) == Some(b"ustar") {
        return Ok(Some(ArchiveFormat::Tar(Compression::None)));
    }
    match detect_compression(head) {
        Compression::Gzip if name.to_ascii_lowercase().ends_with(".gz") => {
            Ok(Some(ArchiveFormat::Gzip))
        }
        Compression::None => Ok(ext_kind),
        c => Ok(Some(ArchiveFormat::Tar(c))),
    }
}

/// Extract `archive` into `dest` using `format` (auto-detected if `None`).
/// Blocking; call from `irori_core::task::spawn_blocking`.
pub fn extract(
    archive: &Path,
    format: Option<ArchiveFormat>,
    dest: &Path,
    opts: ExtractOptions<'_>,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    let format = match format {
        Some(f) => f,
        None => detect_format(archive)
            .with_context(|| format!("inspecting {}", archive.display()))?
            .with_context(|| format!("unsupported archive format: {}", archive.display()))?,
    };
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    match format {
        ArchiveFormat::Zip => zip::extract_zip(archive, dest, opts, cancel),
        ArchiveFormat::Tar(compression) => {
            tar::extract_tar_file(archive, compression, dest, opts, cancel)
        }
        ArchiveFormat::SevenZip => sevenz::extract_7z(archive, dest, opts, cancel),
        ArchiveFormat::Gzip => tar::gunzip_file(archive, dest, cancel),
        ArchiveFormat::Dmg => bail!("disk images (.dmg) must be unpacked with unpack_dmg"),
    }
}

/// Check whether `normalized` starts with a Windows drive prefix (`C:` or `C:/`).
pub(crate) fn has_windows_drive_prefix(normalized: &str) -> bool {
    let bytes = normalized.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Validate a raw archive entry string with backslash normalization.
/// Returns `Ok(None)` for empty/`.` directory placeholders, `Ok(Some(rel))` for
/// safe relative paths, and `Err` for traversal, NUL bytes, or absolute/drive paths.
pub(crate) fn validate_normalized_entry(raw_name: &str) -> Result<Option<PathBuf>> {
    if raw_name.contains('\0') {
        bail!("unsafe path in archive: {raw_name}");
    }
    let normalized = raw_name.replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return Ok(None);
    }
    if normalized.starts_with('/') || has_windows_drive_prefix(&normalized) {
        bail!("unsafe path in archive: {raw_name}");
    }
    let rel = archive_guard::relative_entry_path(Path::new(&normalized))
        .with_context(|| format!("unsafe path in archive: {raw_name}"))?;
    Ok(Some(rel))
}

/// Drop `strip` leading components; `None` when nothing remains. Fails on
/// absolute paths or `..` so entries cannot escape the destination.
pub fn strip_components(path: &Path, strip: usize) -> Result<Option<PathBuf>> {
    if path.components().all(|c| c == Component::CurDir) {
        return Ok(None);
    }
    let rel = archive_guard::relative_entry_path(path)
        .with_context(|| format!("unsafe path in archive: {}", path.display()))?;
    let out: PathBuf = rel.components().skip(strip).collect();
    Ok((!out.as_os_str().is_empty()).then_some(out))
}

/// Apply `strip_components` and `strip_prefix` to a validated relative path.
/// Returns `None` when the entry should be skipped (outside prefix or empty).
pub(crate) fn transform_rel_path(rel: PathBuf, opts: &ExtractOptions<'_>) -> Option<PathBuf> {
    let rel = if opts.strip_components > 0 {
        let stripped: PathBuf = rel.components().skip(opts.strip_components).collect();
        if stripped.as_os_str().is_empty() {
            return None;
        }
        stripped
    } else {
        rel
    };
    let rel = match opts.strip_prefix {
        Some(prefix) => {
            let clean = prefix.trim_end_matches('/');
            if opts.strip_prefix_case_insensitive {
                let mut comps = rel.components();
                let first = comps.next()?;
                let Component::Normal(name) = first else {
                    return None;
                };
                if !name.to_string_lossy().eq_ignore_ascii_case(clean) {
                    return Some(rel);
                }
                let rest: PathBuf = comps.collect();
                if rest.as_os_str().is_empty() {
                    return None;
                }
                rest
            } else {
                match rel.strip_prefix(clean) {
                    Ok(r) if !r.as_os_str().is_empty() => r.to_path_buf(),
                    _ => return None,
                }
            }
        }
        None => rel,
    };
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    (!rel.as_os_str().is_empty()).then_some(rel)
}

/// Remove any pre-existing symbolic link at `target` so `File::create` cannot
/// write through it.
pub(crate) fn remove_symlink_at(target: &Path) -> Result<()> {
    if std::fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_symlink()) {
        std::fs::remove_file(target).with_context(|| format!("replacing {}", target.display()))?;
    }
    Ok(())
}

/// Copy bytes from `reader` into `writer` in 64 KiB chunks, checking
/// cancellation and an optional total byte ceiling on every chunk.
pub(crate) fn copy_bounded(
    reader: &mut dyn Read,
    writer: &mut dyn io::Write,
    cancel: &CancellationToken,
    total_written: &mut u64,
    max_bytes: Option<u64>,
    mut on_chunk: impl FnMut(u64),
) -> Result<ExtractOutcome> {
    let mut buf = [0u8; COPY_BUF_BYTES];
    loop {
        if cancel.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        let read = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        *total_written = total_written.saturating_add(read as u64);
        if let Some(limit) = max_bytes
            && *total_written > limit
        {
            bail!(
                "the archive exceeds the maximum unpacked size ({})",
                irori_core::util::format_bytes(limit)
            );
        }
        if let Some(chunk) = buf.get(..read) {
            writer.write_all(chunk)?;
        }
        on_chunk(read as u64);
    }
    Ok(ExtractOutcome::Done)
}

/// Apply Unix file permissions from an archive entry, always masking off
/// setuid/setgid/sticky bits (`0o7000`).
#[cfg(unix)]
pub(crate) fn apply_unix_mode(path: &Path, raw_mode: u32, normalize: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let perm = if normalize {
        (raw_mode & 0o777) | 0o600
    } else {
        raw_mode & 0o777
    };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(perm))
        .with_context(|| format!("setting permissions on {}", path.display()))
}

#[cfg(not(unix))]
pub(crate) fn apply_unix_mode(_path: &Path, _raw_mode: u32, _normalize: bool) -> Result<()> {
    Ok(())
}

/// If `dest` holds a single top-level directory (ignoring `__MACOSX` and
/// preserving `.app` bundles), lift its children directly into `dest`.
pub fn unwrap_single_top_dir(dest: &Path) -> Result<()> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dest)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy() != "__MACOSX")
        })
        .collect();
    if entries.len() != 1 {
        return Ok(());
    }
    let Some(only) = entries.first() else {
        return Ok(());
    };
    if !only.is_dir()
        || only
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        return Ok(());
    }
    let tmp = dest.join(".irori-unwrap-tmp");
    std::fs::rename(only, &tmp)?;
    for child in std::fs::read_dir(&tmp)?.flatten() {
        let target = dest.join(child.file_name());
        std::fs::rename(child.path(), target)?;
    }
    let _ = std::fs::remove_dir(&tmp);
    Ok(())
}
