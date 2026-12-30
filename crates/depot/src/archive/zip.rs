//! Zip archive extraction, entry inspection, and uncompressed size calculation
//! with `archive_guard` enforcement, symlink policies, and bounded writes.

use std::fs::File;
use std::io::{BufReader, Read as _};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard;
use tokio_util::sync::CancellationToken;

use super::{
    ExtractOptions, ExtractOutcome, MAX_LINK_TARGET, SymlinkPolicy, UnsafePathPolicy,
    apply_unix_mode, copy_bounded, remove_symlink_at, transform_rel_path,
    validate_normalized_entry,
};

/// Sum uncompressed entry sizes from a `.zip` central directory without extracting.
pub fn zip_uncompressed_size(archive: &Path, max_entries: Option<usize>) -> Result<u64> {
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file))
        .with_context(|| format!("{} is not a valid zip archive", archive.display()))?;
    if let Some(limit) = max_entries
        && zip.len() > limit
    {
        bail!("{} holds more than {limit} entries", archive.display());
    }
    let mut total = 0u64;
    for i in 0..zip.len() {
        let entry = zip
            .by_index_raw(i)
            .with_context(|| format!("reading entry {i} of {}", archive.display()))?;
        total = total.saturating_add(entry.size());
    }
    Ok(total)
}

/// Whether `archive` is a valid zip (including self-extracting shell+zip files
/// such as MojoSetup installers) containing at least one entry starting with `prefix`.
pub fn zip_has_entry_prefix(archive: &Path, prefix: &str) -> bool {
    let Ok(file) = File::open(archive) else {
        return false;
    };
    let Ok(mut zip) = zip::ZipArchive::new(BufReader::new(file)) else {
        return false;
    };
    (0..zip.len()).any(|i| {
        zip.by_index_raw(i)
            .map(|f| f.name().is_ok_and(|n| n.starts_with(prefix)))
            .unwrap_or(false)
    })
}

/// Inspect a `.zip` archive's central directory and return the leading folder
/// name when every entry sits under a single top-level directory matching
/// `expected` ASCII case-insensitively (for example eXo `<shortcode>/` zips).
pub fn zip_uniform_prefix_ci(
    archive: &Path,
    expected: &str,
    max_entries: Option<usize>,
) -> Result<Option<String>> {
    use std::path::Component;

    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file))
        .with_context(|| format!("{} is not a valid zip archive", archive.display()))?;
    if let Some(limit) = max_entries
        && zip.len() > limit
    {
        bail!("{} holds more than {limit} entries", archive.display());
    }
    let mut saw_entry = false;
    let mut matched: Option<String> = None;
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i)?;
        let entry_name = entry.name()?.into_owned();
        let normalized = entry_name.replace('\\', "/");
        let Some(rel) = archive_guard::relative_entry_path(Path::new(&normalized)) else {
            bail!("unsafe path in archive: {entry_name}");
        };
        saw_entry = true;
        let first = rel
            .components()
            .next()
            .and_then(|c| match c {
                Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
                _ => None,
            })
            .unwrap_or_default();
        if !first.eq_ignore_ascii_case(expected) {
            return Ok(None);
        }
        if matched.is_none() {
            matched = Some(first);
        }
    }
    Ok(saw_entry.then_some(matched).flatten())
}

pub(super) fn extract_zip(
    archive: &Path,
    dest: &Path,
    mut opts: ExtractOptions<'_>,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let archive_bytes = file.metadata().map(|m| m.len()).ok();
    let max_bytes = opts.limits.effective_max_bytes(archive_bytes);
    let mut zip = zip::ZipArchive::new(BufReader::with_capacity(1 << 20, file))
        .context("the zip file is damaged")?;
    if let Some(limit) = opts.limits.max_entries
        && zip.len() > limit
    {
        bail!("the zip archive holds more than {limit} entries");
    }

    let total: u64 = if opts.progress.is_some() {
        (0..zip.len())
            .filter_map(|i| {
                zip.by_index_raw(i).ok().map(|f| {
                    if opts.zip_progress_uncompressed {
                        f.size()
                    } else {
                        f.compressed_size()
                    }
                })
            })
            .fold(0u64, u64::saturating_add)
    } else {
        0
    };

    let mut progress_done = 0u64;
    let mut total_written = 0u64;

    for i in 0..zip.len() {
        if cancel.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        let mut entry = zip.by_index(i).context("the zip file is damaged")?;
        let entry_compressed = entry.compressed_size();
        let raw_name: Option<String> = entry.name().ok().map(|s| s.into_owned());
        let is_symlink =
            entry.is_symlink() || entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000);

        let clean_rel = if opts.normalize_backslashes {
            let Some(raw) = raw_name.as_deref() else {
                bail!("the zip archive contains an unreadable entry name");
            };
            match validate_normalized_entry(raw) {
                Ok(Some(rel)) => rel,
                Ok(None) => continue,
                Err(e) => match opts.unsafe_paths {
                    UnsafePathPolicy::Fail => return Err(e),
                    UnsafePathPolicy::SkipAndWarn => {
                        tracing::warn!("skipped unsafe archive entry {raw}");
                        continue;
                    }
                },
            }
        } else {
            let trimmed_empty = raw_name
                .as_deref()
                .is_some_and(|n| matches!(n.trim_matches('/'), "" | "."));
            if trimmed_empty {
                continue;
            }
            match archive_guard::zip_entry_path(entry.enclosed_name(), raw_name.as_deref()) {
                Some(rel) => rel,
                None => match opts.unsafe_paths {
                    UnsafePathPolicy::Fail => {
                        bail!(
                            "the zip file holds an unsafe path: {}",
                            raw_name.as_deref().unwrap_or_default()
                        );
                    }
                    UnsafePathPolicy::SkipAndWarn => {
                        tracing::warn!("skipped unsafe archive entry {:?}", raw_name);
                        continue;
                    }
                },
            }
        };

        let Some(rel) = transform_rel_path(clean_rel, &opts) else {
            if !opts.zip_progress_uncompressed {
                progress_done = progress_done.saturating_add(entry_compressed);
            }
            continue;
        };

        let target = dest.join(&rel);
        let is_dir = entry.is_dir()
            || (opts.normalize_backslashes
                && raw_name
                    .as_deref()
                    .is_some_and(|n| n.ends_with('/') || n.ends_with('\\')));

        if is_dir {
            archive_guard::ensure_no_symlinks(dest, &rel)?;
            std::fs::create_dir_all(&target)
                .with_context(|| format!("creating {}", target.display()))?;
            if !opts.zip_progress_uncompressed {
                progress_done = progress_done.saturating_add(entry_compressed);
                if let Some(cb) = opts.progress.as_deref_mut() {
                    cb(progress_done, total);
                }
            }
            continue;
        }

        let parent = rel.parent().unwrap_or(Path::new(""));
        archive_guard::ensure_no_symlinks(dest, parent)?;
        std::fs::create_dir_all(dest.join(parent))
            .with_context(|| format!("creating {}", dest.join(parent).display()))?;

        if is_symlink {
            match opts.symlinks {
                SymlinkPolicy::Reject => {
                    bail!(
                        "unsafe symbolic link in archive: {}",
                        raw_name.as_deref().unwrap_or_default()
                    );
                }
                SymlinkPolicy::Skip => {
                    if !opts.zip_progress_uncompressed {
                        progress_done = progress_done.saturating_add(entry_compressed);
                    }
                    continue;
                }
                SymlinkPolicy::AllowInside | SymlinkPolicy::AllowInsideUnixOnly => {
                    let mut link_target = String::new();
                    (&mut entry)
                        .take(MAX_LINK_TARGET)
                        .read_to_string(&mut link_target)
                        .with_context(|| format!("reading symlink {}", rel.display()))?;
                    #[cfg(not(unix))]
                    if opts.symlinks == SymlinkPolicy::AllowInsideUnixOnly {
                        bail!("This archive requires Unix symbolic links");
                    }
                    if let Some(skip_fn) = opts.skip_symlink
                        && skip_fn(&rel, Path::new(&link_target))
                    {
                        tracing::warn!(
                            "skipping external symlink in archive: {} -> {link_target}",
                            rel.display()
                        );
                        continue;
                    }
                    if archive_guard::check_symlink(dest, &rel, Path::new(&link_target))? {
                        #[cfg(unix)]
                        std::os::unix::fs::symlink(&link_target, &target)
                            .with_context(|| format!("creating link {}", target.display()))?;
                    }
                }
            }
            if !opts.zip_progress_uncompressed {
                progress_done = progress_done.saturating_add(entry_compressed);
                if let Some(cb) = opts.progress.as_deref_mut() {
                    cb(progress_done, total);
                }
            }
            continue;
        }

        remove_symlink_at(&target)?;
        let mode = entry.unix_mode();
        let mut out =
            File::create(&target).with_context(|| format!("writing {}", target.display()))?;
        let outcome = copy_bounded(
            &mut entry,
            &mut out,
            cancel,
            &mut total_written,
            max_bytes,
            |chunk| {
                if opts.zip_progress_uncompressed {
                    progress_done = progress_done.saturating_add(chunk);
                }
            },
        )
        .with_context(|| format!("unpacking {}", target.display()))?;
        if outcome.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        drop(out);
        if let Some(raw_mode) = mode {
            apply_unix_mode(&target, raw_mode, opts.normalize_unix_modes)?;
        }
        if !opts.zip_progress_uncompressed {
            progress_done = progress_done.saturating_add(entry_compressed);
        }
        if let Some(cb) = opts.progress.as_deref_mut() {
            cb(progress_done, total);
        }
    }

    if let Some(cb) = opts.progress.as_deref_mut() {
        cb(total, total);
    }
    Ok(ExtractOutcome::Done)
}
