//! Tar archive and single-gzip extraction with multi-stream decompression,
//! `archive_guard` symlink/hard-link enforcement, and chunk-level cancellation.

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Component, Path};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard;
use tokio_util::sync::CancellationToken;

use super::{
    Compression, ExtractOptions, ExtractOutcome, SymlinkPolicy, UnsafePathPolicy, apply_unix_mode,
    copy_bounded, remove_symlink_at, transform_rel_path,
};

struct CountingReader<R> {
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Wrap `reader` with the multi-stream decompressor for `compression`.
pub fn decompress_reader<'a>(
    compression: Compression,
    reader: impl Read + 'a,
) -> Result<Box<dyn Read + 'a>> {
    Ok(match compression {
        Compression::Gzip => Box::new(flate2::read::MultiGzDecoder::new(reader)),
        Compression::Bzip2 => Box::new(bzip2::read::MultiBzDecoder::new(reader)),
        Compression::Xz => Box::new(xz2::read::XzDecoder::new_multi_decoder(reader)),
        Compression::Lzma => Box::new(xz2::read::XzDecoder::new_stream(
            reader,
            xz2::stream::Stream::new_lzma_decoder(u64::MAX)?,
        )),
        Compression::Zstd => {
            Box::new(zstd::stream::read::Decoder::new(reader).context("invalid zstd archive")?)
        }
        Compression::None => Box::new(reader),
    })
}

pub(super) fn extract_tar_file(
    archive: &Path,
    compression: Compression,
    dest: &Path,
    opts: ExtractOptions<'_>,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let count = Arc::new(AtomicU64::new(0));
    let reader = CountingReader {
        inner: BufReader::with_capacity(1 << 20, file),
        count: Arc::clone(&count),
    };
    let decoded = decompress_reader(compression, reader)?;
    extract_tar_inner(decoded, dest, opts, cancel, Some((count, total)))
        .with_context(|| format!("extracting {}", archive.display()))
}

/// Extract an already-positioned tar stream into `dest` (for example ZOOM
/// Makeself embedded tarballs or in-memory buffers).
pub fn extract_tar_reader(
    reader: impl Read,
    compression: Compression,
    dest: &Path,
    opts: ExtractOptions<'_>,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let decoded = decompress_reader(compression, reader)?;
    extract_tar_inner(decoded, dest, opts, cancel, None)
}

fn extract_tar_inner(
    decoded: impl Read,
    dest: &Path,
    mut opts: ExtractOptions<'_>,
    cancel: &CancellationToken,
    progress_source: Option<(Arc<AtomicU64>, u64)>,
) -> Result<ExtractOutcome> {
    let max_bytes = opts
        .limits
        .effective_max_bytes(progress_source.as_ref().map(|(_, t)| *t));
    let mut tar = tar::Archive::new(decoded);
    let mut entry_count = 0usize;
    let mut total_written = 0u64;
    let mut wrote_any = false;

    for entry in tar.entries().context("the archive is damaged")? {
        if cancel.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        let mut entry = entry.context("the archive is damaged")?;
        let kind = entry.header().entry_type();
        use tar::EntryType as T;
        if !matches!(
            kind,
            T::Regular | T::Continuous | T::Directory | T::Symlink | T::Link | T::GNUSparse
        ) {
            continue;
        }

        let raw_path = entry.path().context("the archive is damaged")?.into_owned();
        if raw_path.components().all(|c| c == Component::CurDir) {
            continue;
        }
        let Some(clean_rel) = archive_guard::relative_entry_path(&raw_path) else {
            match opts.unsafe_paths {
                UnsafePathPolicy::Fail => {
                    bail!("unsafe path in archive: {}", raw_path.display());
                }
                UnsafePathPolicy::SkipAndWarn => {
                    tracing::warn!("skipped unsafe archive entry {}", raw_path.display());
                    continue;
                }
            }
        };
        let Some(rel) = transform_rel_path(clean_rel, &opts) else {
            continue;
        };

        entry_count += 1;
        if let Some(limit) = opts.limits.max_entries
            && entry_count > limit
        {
            bail!("the archive holds more than {limit} entries");
        }

        // Old tar headers mark folders with a trailing slash only.
        let is_dir = kind.is_dir() || entry.path_bytes().ends_with(b"/");
        let target = dest.join(&rel);

        if is_dir {
            archive_guard::ensure_no_symlinks(dest, &rel)?;
            std::fs::create_dir_all(&target)
                .with_context(|| format!("creating {}", target.display()))?;
            report_tar_progress(
                opts.progress.as_deref_mut(),
                &progress_source,
                total_written,
            );
            continue;
        }

        let parent = rel.parent().unwrap_or(Path::new(""));
        archive_guard::ensure_no_symlinks(dest, parent)?;
        std::fs::create_dir_all(dest.join(parent))
            .with_context(|| format!("creating {}", dest.join(parent).display()))?;

        if kind.is_hard_link() {
            let link = entry
                .link_name()
                .context("the archive is damaged")?
                .context("hard link without a target")?
                .into_owned();
            let unsafe_link = || {
                anyhow::anyhow!(
                    "unsafe link in archive: {} -> {}",
                    rel.display(),
                    link.display()
                )
            };
            let source_clean = archive_guard::relative_entry_path(&link).ok_or_else(unsafe_link)?;
            let Some(source_rel) = transform_rel_path(source_clean, &opts) else {
                continue;
            };
            archive_guard::ensure_no_symlinks(dest, source_rel.parent().unwrap_or(Path::new("")))?;
            let source = dest.join(&source_rel);
            // Only regular files: some systems follow a symlink when hard
            // linking it, and the copy fallback always does.
            if !std::fs::symlink_metadata(&source).is_ok_and(|m| m.is_file()) {
                return Err(unsafe_link());
            }
            let _ = std::fs::remove_file(&target);
            if std::fs::hard_link(&source, &target).is_err() {
                std::fs::copy(&source, &target)
                    .with_context(|| format!("linking {}", target.display()))?;
            }
            wrote_any = true;
            report_tar_progress(
                opts.progress.as_deref_mut(),
                &progress_source,
                total_written,
            );
            continue;
        }

        if kind.is_symlink() {
            let link = entry
                .link_name()
                .context("the archive is damaged")?
                .context("symbolic link without a target")?
                .into_owned();
            match opts.symlinks {
                SymlinkPolicy::Reject => {
                    bail!(
                        "unsafe link in archive: {} -> {}",
                        rel.display(),
                        link.display()
                    );
                }
                SymlinkPolicy::Skip => continue,
                SymlinkPolicy::AllowInside | SymlinkPolicy::AllowInsideUnixOnly => {
                    if let Some(skip_fn) = opts.skip_symlink
                        && skip_fn(&rel, &link)
                    {
                        tracing::warn!(
                            "skipping external system config symlink in archive: {} -> {}",
                            rel.display(),
                            link.display()
                        );
                        continue;
                    }
                    if archive_guard::check_symlink(dest, &rel, &link)? {
                        create_tar_symlink(&link, &target, dest)?;
                    }
                }
            }
            wrote_any = true;
            report_tar_progress(
                opts.progress.as_deref_mut(),
                &progress_source,
                total_written,
            );
            continue;
        }

        // Regular, Continuous, or GNUSparse file.
        remove_symlink_at(&target)?;
        let mtime = entry.header().mtime().ok();
        let mode = entry.header().mode().ok();
        let mut out =
            File::create(&target).with_context(|| format!("writing {}", target.display()))?;
        let outcome = copy_bounded(
            &mut entry,
            &mut out,
            cancel,
            &mut total_written,
            max_bytes,
            |_| {
                if let Some(cb) = opts.progress.as_deref_mut()
                    && let Some((counter, total)) = &progress_source
                {
                    cb(counter.load(Ordering::Relaxed), *total);
                }
            },
        )
        .with_context(|| format!("extracting {}", rel.display()))?;
        if outcome.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        if let Some(secs) = mtime {
            let _ = out.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
        }
        drop(out);
        if let Some(raw_mode) = mode {
            apply_unix_mode(&target, raw_mode, opts.normalize_unix_modes)?;
        }
        wrote_any = true;
        report_tar_progress(
            opts.progress.as_deref_mut(),
            &progress_source,
            total_written,
        );
    }

    if opts.require_non_empty && !wrote_any {
        bail!("the archive contains no files");
    }
    if let Some(cb) = opts.progress.as_deref_mut()
        && let Some((_, total)) = &progress_source
    {
        cb(*total, *total);
    }
    Ok(ExtractOutcome::Done)
}

fn report_tar_progress<'a>(
    cb: Option<&mut (dyn FnMut(u64, u64) + 'a)>,
    source: &Option<(Arc<AtomicU64>, u64)>,
    total_written: u64,
) {
    if let Some(cb) = cb {
        match source {
            Some((counter, total)) => cb(counter.load(Ordering::Relaxed), *total),
            None => cb(total_written, 0),
        }
    }
}

/// Recreate a validated symbolic link at `target` pointing to `link`.
///
/// On Windows, uses `symlink_dir` when the resolved target already exists as a
/// directory and `symlink_file` otherwise (matching `tar::Entry::unpack`).
#[cfg(unix)]
fn create_tar_symlink(link: &Path, target: &Path, _dest: &Path) -> Result<()> {
    std::os::unix::fs::symlink(link, target)
        .with_context(|| format!("linking {}", target.display()))
}

#[cfg(windows)]
fn create_tar_symlink(link: &Path, target: &Path, dest: &Path) -> Result<()> {
    let resolved = target.parent().unwrap_or(dest).join(link);
    let res = if std::fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
        std::os::windows::fs::symlink_dir(link, target)
    } else {
        std::os::windows::fs::symlink_file(link, target)
    };
    res.with_context(|| format!("linking {}", target.display()))
}

#[cfg(not(any(unix, windows)))]
fn create_tar_symlink(_link: &Path, _target: &Path, _dest: &Path) -> Result<()> {
    Ok(())
}

/// Decompress a single `.gz` file into `dest`, named without its `.gz` suffix.
pub fn gunzip_file(
    archive: &Path,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    let name = archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let out_name = name
        .strip_suffix(".gz")
        .filter(|n| !n.is_empty())
        .unwrap_or("file");
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut input = flate2::read::MultiGzDecoder::new(BufReader::new(
        File::open(archive).with_context(|| format!("opening {}", archive.display()))?,
    ));
    let target = dest.join(out_name);
    remove_symlink_at(&target)?;
    let mut out = File::create(&target).with_context(|| format!("writing {}", target.display()))?;
    let mut total_written = 0u64;
    copy_bounded(
        &mut input,
        &mut out,
        cancel,
        &mut total_written,
        None,
        |_| {},
    )
    .with_context(|| format!("{} is damaged", archive.display()))
}
