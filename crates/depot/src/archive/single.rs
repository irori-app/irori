//! Selective and single-entry extraction helpers for tool binaries (`ludusavi`,
//! `aria2c`, `ffmpeg`), self-update binaries, and bounded in-memory zip reads.

use std::fs::File;
use std::io::{self, BufReader, Cursor, Read as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::archive_guard;
use tokio_util::sync::CancellationToken;

use super::{ArchiveFormat, Compression, ExtractOutcome, copy_bounded, tar::decompress_reader};

/// Extract a single matching regular file from a `.zip` or `.tar.*` archive
/// atomically into `dest_file` (writes `<dest_file>.part`, `sync_all`, optional
/// Unix `0o755`, then `irori_core_io::fs_part::finalize_part`).
///
/// Archive entry paths never control the destination path.
pub fn extract_single_entry(
    archive: &Path,
    format: ArchiveFormat,
    dest_file: &Path,
    max_bytes: u64,
    make_executable: bool,
    cancel: &CancellationToken,
    matches_entry: impl Fn(&str) -> bool,
) -> Result<ExtractOutcome> {
    match format {
        ArchiveFormat::Zip => extract_single_from_zip(
            archive,
            dest_file,
            max_bytes,
            make_executable,
            cancel,
            matches_entry,
        ),
        ArchiveFormat::Tar(compression) => extract_single_from_tar(
            archive,
            compression,
            dest_file,
            max_bytes,
            make_executable,
            cancel,
            matches_entry,
        ),
        other => bail!("single-entry extraction does not support {other:?}"),
    }
}

fn extract_single_from_zip(
    archive: &Path,
    dest_file: &Path,
    max_bytes: u64,
    make_executable: bool,
    cancel: &CancellationToken,
    matches_entry: impl Fn(&str) -> bool,
) -> Result<ExtractOutcome> {
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).context("the archive is damaged")?;
    let index = (0..zip.len())
        .find(|&i| {
            zip.by_index(i).is_ok_and(|e| {
                e.is_file()
                    && !e.is_symlink()
                    && e.name().is_ok_and(|n| matches_entry(&n.replace('\\', "/")))
            })
        })
        .context("expected file not found in archive")?;
    let mut entry = zip.by_index(index).context("the archive is damaged")?;
    write_entry_atomic(&mut entry, dest_file, max_bytes, make_executable, cancel)
}

fn extract_single_from_tar(
    archive: &Path,
    compression: Compression,
    dest_file: &Path,
    max_bytes: u64,
    make_executable: bool,
    cancel: &CancellationToken,
    matches_entry: impl Fn(&str) -> bool,
) -> Result<ExtractOutcome> {
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let decoded = decompress_reader(compression, BufReader::new(file))?;
    let mut tar = tar::Archive::new(decoded);
    for entry in tar.entries().context("the archive is damaged")? {
        if cancel.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        let mut entry = entry.context("the archive is damaged")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().context("the archive is damaged")?.into_owned();
        let normalized = path.to_string_lossy().replace('\\', "/");
        if matches_entry(&normalized) {
            return write_entry_atomic(&mut entry, dest_file, max_bytes, make_executable, cancel);
        }
    }
    bail!("expected file not found in archive")
}

fn part_path(dest_file: &Path) -> PathBuf {
    let mut os = dest_file.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

fn write_entry_atomic(
    reader: &mut dyn io::Read,
    dest_file: &Path,
    max_bytes: u64,
    make_executable: bool,
    cancel: &CancellationToken,
) -> Result<ExtractOutcome> {
    if let Some(dir) = dest_file.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let partial = part_path(dest_file);
    let mut total_written = 0u64;
    let outcome = (|| -> Result<ExtractOutcome> {
        let mut out =
            File::create(&partial).with_context(|| format!("creating {}", partial.display()))?;
        let res = copy_bounded(
            reader,
            &mut out,
            cancel,
            &mut total_written,
            Some(max_bytes),
            |_| {},
        )?;
        if res.is_cancelled() {
            return Ok(ExtractOutcome::Cancelled);
        }
        if total_written == 0 {
            bail!("the extracted file is empty");
        }
        out.sync_all()?;
        Ok(ExtractOutcome::Done)
    })();

    match outcome {
        Ok(ExtractOutcome::Cancelled) => {
            let _ = std::fs::remove_file(&partial);
            return Ok(ExtractOutcome::Cancelled);
        }
        Err(err) => {
            let _ = std::fs::remove_file(&partial);
            return Err(err);
        }
        Ok(ExtractOutcome::Done) => {}
    }

    #[cfg(unix)]
    if make_executable {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(err) = std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))
        {
            let _ = std::fs::remove_file(&partial);
            return Err(err).context("setting executable permissions");
        }
    }
    #[cfg(not(unix))]
    let _ = make_executable;

    if let Err(err) = irori_core_io::fs_part::finalize_part(&partial, dest_file) {
        let _ = std::fs::remove_file(&partial);
        return Err(err).with_context(|| format!("finalizing {}", dest_file.display()));
    }
    Ok(ExtractOutcome::Done)
}

/// Extract multiple regular files from a `.tar.*` archive into `out_dir` using
/// caller-chosen fixed filenames returned by `select_name`.
pub fn extract_tar_entries_filtered(
    archive: &Path,
    compression: Compression,
    out_dir: &Path,
    make_executable: bool,
    select_name: impl Fn(&Path) -> Option<String>,
) -> Result<Vec<String>> {
    std::fs::create_dir_all(out_dir).with_context(|| format!("creating {}", out_dir.display()))?;
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let decoded = decompress_reader(compression, BufReader::new(file))?;
    let mut tar = tar::Archive::new(decoded);
    let mut names = Vec::new();
    for entry in tar.entries().context("the archive is damaged")? {
        let mut entry = entry.context("the archive is damaged")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().context("the archive is damaged")?.into_owned();
        let Some(name) = select_name(&path) else {
            continue;
        };
        let dest = out_dir.join(&name);
        let mut out = File::create(&dest).with_context(|| format!("writing {}", dest.display()))?;
        io::copy(&mut entry, &mut out).context("unpacking archive entry")?;
        #[cfg(unix)]
        if make_executable {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))?;
        }
        #[cfg(not(unix))]
        let _ = make_executable;
        names.push(name);
    }
    Ok(names)
}

/// Extract multiple regular files from a `.zip` archive into `out_dir` using
/// caller-chosen fixed filenames returned by `select_name`.
pub fn extract_zip_entries_filtered(
    archive: &Path,
    out_dir: &Path,
    select_name: impl Fn(&str) -> Option<String>,
) -> Result<Vec<String>> {
    std::fs::create_dir_all(out_dir).with_context(|| format!("creating {}", out_dir.display()))?;
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).context("the archive is damaged")?;
    let mut names = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).context("the archive is damaged")?;
        if !entry.is_file() || entry.is_symlink() {
            continue;
        }
        let Ok(raw) = entry.name() else {
            continue;
        };
        let normalized = raw.replace('\\', "/");
        let Some(name) = select_name(&normalized) else {
            continue;
        };
        let dest = out_dir.join(&name);
        let mut out = File::create(&dest).with_context(|| format!("writing {}", dest.display()))?;
        io::copy(&mut entry, &mut out).context("unpacking archive entry")?;
        names.push(name);
    }
    Ok(names)
}

/// Read a single named entry from an in-memory `.zip` buffer (including
/// self-extracting executables with an appended zip) up to `max_bytes`.
pub fn read_zip_entry_in_memory(archive: &[u8], name: &str, max_bytes: u64) -> Result<Vec<u8>> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(archive)).context("the zip archive is damaged")?;
    let mut entry = zip
        .by_name(name)
        .with_context(|| format!("archive has no {name}"))?;
    let mut bytes = Vec::new();
    (&mut entry)
        .take(max_bytes)
        .read_to_end(&mut bytes)
        .with_context(|| format!("could not unpack {name}"))?;
    Ok(bytes)
}

/// Read filtered regular entries from an in-memory `.zip` buffer, validating
/// every entry path via `archive_guard::relative_entry_path` and enforcing
/// `max_files` and `max_total_bytes`.
pub fn read_zip_entries_in_memory(
    archive: &[u8],
    max_files: usize,
    max_total_bytes: u64,
    mut map_path: impl FnMut(&Path) -> Option<PathBuf>,
) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(archive)).context("the zip archive is damaged")?;
    let mut out = Vec::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(rel) = entry
            .enclosed_name()
            .and_then(|p| archive_guard::relative_entry_path(&p))
        else {
            continue;
        };
        let Some(mapped) = map_path(&rel) else {
            continue;
        };
        if out.len() >= max_files {
            bail!("archive exceeds maximum file count ({max_files})");
        }
        let remaining = max_total_bytes.saturating_sub(total);
        let mut bytes = Vec::with_capacity(entry.size().min(16 << 20) as usize);
        (&mut entry)
            .take(remaining.saturating_add(1))
            .read_to_end(&mut bytes)?;
        total = total.saturating_add(bytes.len() as u64);
        if total > max_total_bytes {
            bail!("archive exceeds maximum extracted size");
        }
        out.push((mapped, bytes));
    }
    Ok(out)
}
