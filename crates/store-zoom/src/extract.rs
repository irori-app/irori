//! Native extraction of downloaded archives (blocking; run on the blocking pool).
//!
//! Tar archives (`.tar`, gzip, bzip2, xz, lzma, zstd), zip archives, MojoSetup
//! `.sh` installers (a shell stub followed by a zip; only `data/noarch/` is
//! the game) and makeself `.sh`/`.run` installers (a shell stub followed by
//! compressed tarballs) are unpacked in-process through [`irori_depot::archive`].
//! Nothing in an archive can write or link outside the destination folder:
//! entries with absolute or `..` paths are skipped, and links pointing outside
//! it or entries written through a link fail the extraction. Other formats are
//! left to the caller.

#[cfg(test)]
pub(crate) mod tests;

use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read, Seek as _, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;
use irori_depot::archive::{
    self, ArchiveFormat, Compression, ExtractOptions, SymlinkPolicy, UnsafePathPolicy,
};
use once_cell::sync::Lazy;
use regex::bytes::Regex;

/// What a downloaded file is, judged by name and content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Tar,
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
    /// `.tar.lzma` (LZMA-alone stream).
    TarLzma,
    /// Compression we cannot decode natively (lzip); use system `tar`.
    TarOther,
    Zip,
    /// MojoSetup installer: shell stub + zip with the game under `data/noarch/`.
    MojoSetup,
    /// Makeself self-extracting shell archive (see [`makeself_layout`]).
    Makeself,
    /// Windows executable (installer).
    WindowsExe,
    /// Anything else (a standalone binary, AppImage, part of a multi-file set).
    Other,
}

/// Classify a file (blocking: may open it to look inside `.sh` files).
pub fn classify(path: &Path) -> ArchiveKind {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ends = |exts: &[&str]| exts.iter().any(|e| name.ends_with(e));
    if ends(&[".tar.gz", ".tgz"]) {
        ArchiveKind::TarGz
    } else if ends(&[".tar.xz", ".txz"]) {
        ArchiveKind::TarXz
    } else if ends(&[".tar.zst", ".tzst"]) {
        ArchiveKind::TarZst
    } else if ends(&[".tar"]) {
        ArchiveKind::Tar
    } else if ends(&[".tar.bz2", ".tbz2", ".tbz"]) {
        ArchiveKind::TarBz2
    } else if ends(&[".tar.lzma", ".tlz"]) {
        ArchiveKind::TarLzma
    } else if ends(&[".tar.lz"]) {
        ArchiveKind::TarOther
    } else if ends(&[".zip"]) {
        ArchiveKind::Zip
    } else if ends(&[".exe"]) {
        ArchiveKind::WindowsExe
    } else if ends(&[".sh", ".run"]) {
        if archive::zip_has_entry_prefix(path, "data/noarch/") {
            ArchiveKind::MojoSetup
        } else if read_makeself_layout(path).is_some() {
            ArchiveKind::Makeself
        } else {
            // A plain script or a self-extractor we do not understand.
            ArchiveKind::Other
        }
    } else {
        ArchiveKind::Other
    }
}

/// Where a makeself archive's payload is: it starts after the first `lines`
/// lines of the file (the script) and holds one tarball per size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MakeselfLayout {
    /// Byte offset of the first tarball.
    pub offset: u64,
    /// Sizes of the tarballs, in order; empty means "the rest of the file".
    pub sizes: Vec<u64>,
}

/// How much of a makeself file to read looking for its script header
/// (licenses can be embedded in it).
const MAKESELF_HEADER_MAX: u64 = 8 << 20;

/// Parse the script header of a makeself archive: `offset=`head -n <lines>
/// "$1" | wc -c`` (makeself 2.x) or `skip="<lines>"` (older), and
/// `filesizes="<n> …"`.
pub fn makeself_layout(head: &[u8]) -> Option<MakeselfLayout> {
    #[expect(clippy::expect_used, reason = "valid regex")]
    static LINES: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r#"head -n\s*"?(\d+)"?\s+"?\$[01]"?|\bskip="?(\d+)"?"#).expect("valid regex")
    });
    #[expect(clippy::expect_used, reason = "valid regex")]
    static SIZES: Lazy<Regex> =
        Lazy::new(|| Regex::new(r#"\bfilesizes="([0-9 ]*)""#).expect("valid regex"));
    if !head.starts_with(b"#!") {
        return None;
    }
    let caps = LINES.captures(head)?;
    let lines: usize = std::str::from_utf8(caps.get(1).or(caps.get(2))?.as_bytes())
        .ok()?
        .parse()
        .ok()?;
    let offset = head
        .iter()
        .enumerate()
        .filter(|(_, b)| **b == b'\n')
        .nth(lines.checked_sub(1)?)
        .map(|(i, _)| i as u64 + 1)?;
    let sizes = SIZES
        .captures(head)
        .and_then(|c| std::str::from_utf8(&c[1]).ok().map(str::to_string))
        .map(|s| {
            s.split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    Some(MakeselfLayout { offset, sizes })
}

fn read_makeself_layout(path: &Path) -> Option<MakeselfLayout> {
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(MAKESELF_HEADER_MAX)
        .read_to_end(&mut head)
        .ok()?;
    makeself_layout(&head)
}

/// Reports `(bytes_read, total_bytes)` of the archive while extracting.
pub type ExtractProgress<'a> = &'a mut dyn FnMut(u64, u64);

/// Extract `archive` of `kind` into `dest`. Returns `false` when cancelled.
pub fn extract(
    archive: &Path,
    kind: ArchiveKind,
    dest: &Path,
    cancel: &CancellationToken,
    progress: ExtractProgress<'_>,
) -> Result<bool> {
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let res = match kind {
        ArchiveKind::Tar => extract_standard(
            archive,
            ArchiveFormat::Tar(Compression::None),
            None,
            dest,
            cancel,
            progress,
        ),
        ArchiveKind::TarGz => extract_standard(
            archive,
            ArchiveFormat::Tar(Compression::Gzip),
            None,
            dest,
            cancel,
            progress,
        ),
        ArchiveKind::TarXz => extract_standard(
            archive,
            ArchiveFormat::Tar(Compression::Xz),
            None,
            dest,
            cancel,
            progress,
        ),
        ArchiveKind::TarZst => extract_standard(
            archive,
            ArchiveFormat::Tar(Compression::Zstd),
            None,
            dest,
            cancel,
            progress,
        ),
        ArchiveKind::TarBz2 => extract_standard(
            archive,
            ArchiveFormat::Tar(Compression::Bzip2),
            None,
            dest,
            cancel,
            progress,
        ),
        ArchiveKind::TarLzma => extract_standard(
            archive,
            ArchiveFormat::Tar(Compression::Lzma),
            None,
            dest,
            cancel,
            progress,
        ),
        ArchiveKind::Makeself => extract_makeself(archive, dest, cancel, progress),
        ArchiveKind::Zip => {
            extract_standard(archive, ArchiveFormat::Zip, None, dest, cancel, progress)
        }
        ArchiveKind::MojoSetup => extract_standard(
            archive,
            ArchiveFormat::Zip,
            Some("data/noarch/"),
            dest,
            cancel,
            progress,
        ),
        other => bail!("{other:?} files cannot be extracted natively"),
    };
    res.with_context(|| {
        format!(
            "extracting {}",
            archive.file_name().unwrap_or_default().to_string_lossy()
        )
    })
}

fn extract_standard(
    archive: &Path,
    format: ArchiveFormat,
    strip_prefix: Option<&str>,
    dest: &Path,
    cancel: &CancellationToken,
    progress: ExtractProgress<'_>,
) -> Result<bool> {
    let outcome = archive::extract(
        archive,
        Some(format),
        dest,
        ExtractOptions {
            strip_prefix,
            symlinks: SymlinkPolicy::AllowInsideUnixOnly,
            unsafe_paths: UnsafePathPolicy::SkipAndWarn,
            progress: Some(progress),
            ..Default::default()
        },
        cancel,
    )?;
    Ok(outcome.is_done())
}

struct Counting<R> {
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Compression of an embedded makeself tarball from its first bytes.
fn sniff_makeself(head: &[u8]) -> Option<Compression> {
    match archive::detect_compression(head) {
        Compression::None if head.get(257..262) == Some(b"ustar") => Some(Compression::None),
        Compression::None => None,
        c => Some(c),
    }
}

/// Unpack the tarballs of a makeself archive into `dest`, as its own
/// `--noexec --target dest` would, without running the script.
fn extract_makeself(
    archive: &Path,
    dest: &Path,
    cancel: &CancellationToken,
    progress: ExtractProgress<'_>,
) -> Result<bool> {
    let layout = read_makeself_layout(archive).context("not a makeself archive")?;
    let mut file = File::open(archive)?;
    let len = file.metadata()?.len();
    let sizes = if layout.sizes.is_empty() {
        vec![len.saturating_sub(layout.offset)]
    } else {
        layout.sizes.clone()
    };
    let total: u64 = sizes.iter().sum();
    if layout.offset + total > len {
        bail!("the installer is incomplete");
    }
    file.seek(SeekFrom::Start(layout.offset))?;
    let count = Arc::new(AtomicU64::new(0));
    let mut done_before = 0u64;
    for size in sizes {
        let mut reader = BufReader::with_capacity(
            1 << 20,
            Counting {
                inner: (&mut file).take(size),
                count: count.clone(),
            },
        );
        let compression = sniff_makeself(reader.fill_buf()?)
            .context("the installer's payload is encrypted or uses an unsupported compression")?;
        let mut on_progress = |_: u64, _: u64| progress(count.load(Ordering::Relaxed), total);
        let outcome = archive::extract_tar_reader(
            &mut reader,
            compression,
            dest,
            ExtractOptions {
                symlinks: SymlinkPolicy::AllowInsideUnixOnly,
                unsafe_paths: UnsafePathPolicy::SkipAndWarn,
                progress: Some(&mut on_progress),
                ..Default::default()
            },
            cancel,
        )?;
        if outcome.is_cancelled() {
            return Ok(false);
        }
        // Skip whatever the tar reader left of this tarball (padding).
        io::copy(&mut reader, &mut io::sink())?;
        drop(reader);
        done_before += size;
        file.seek(SeekFrom::Start(layout.offset + done_before))?;
    }
    progress(total, total);
    Ok(true)
}
