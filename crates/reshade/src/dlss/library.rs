//! Content-addressed local library for user-imported DLSS / NGX DLLs.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;

use super::{DlssLibraryEntry, DlssLibraryIndex, inspect_ngx_dll};
use crate::ReshadeError;
use crate::journal;
use crate::layer::GraphicsMod;

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Path of a content-addressed DLL blob inside `library_dir`.
pub(crate) fn library_blob_path(library_dir: &Path, sha256: &str) -> Result<PathBuf> {
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        bail!("Invalid DLSS library entry identifier");
    }
    Ok(library_dir.join(format!("{sha256}.dll")))
}

/// Load the local DLSS / NGX library index, returning an empty index when absent.
/// Blocking.
pub fn load_library(index_path: &Path) -> Result<DlssLibraryIndex> {
    let mut index = json_store::read::<DlssLibraryIndex>(index_path)?.unwrap_or_default();
    sort_entries(&mut index.entries);
    Ok(index)
}

fn save_library(index_path: &Path, index: &mut DlssLibraryIndex) -> Result<()> {
    sort_entries(&mut index.entries);
    json_store::write(index_path, index).context("Could not save the local DLSS library index")
}

fn sort_entries(entries: &mut [DlssLibraryEntry]) {
    irori_core::util::sort_by(entries, |a, b| {
        a.kind
            .sort_rank()
            .cmp(&b.kind.sort_rank())
            .then_with(|| a.file_name.cmp(&b.file_name))
            .then_with(|| b.version.cmp(&a.version))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Validate and import a local `nvngx_*.dll` into `library_dir` and `index_path`.
/// Deduplicates by SHA-256: if an entry with the same hash is already stored
/// and its blob verifies on disk, returns the existing entry without copying.
/// Blocking.
pub fn import_local_dll(
    library_dir: &Path,
    index_path: &Path,
    src: &Path,
    source_label: &str,
) -> Result<DlssLibraryEntry> {
    let inspected = inspect_ngx_dll(src)?;
    let blob = library_blob_path(library_dir, &inspected.sha256)?;
    let mut index = load_library(index_path)?;

    let blob_ok = blob.is_file()
        && journal::sha256_file_with_size(&blob)
            .is_ok_and(|(h, sz)| h == inspected.sha256 && sz == inspected.size);
    if !blob_ok {
        std::fs::create_dir_all(library_dir)
            .with_context(|| format!("Could not create {}", library_dir.display()))?;
        journal::copy_file_atomic_pub(src, &blob)?;
        let (written_sha, written_size) = journal::sha256_file_with_size(&blob)?;
        if written_sha != inspected.sha256 || written_size != inspected.size {
            if let Err(e) = std::fs::remove_file(&blob) {
                tracing::warn!("cleaning corrupt DLSS blob {}: {e}", blob.display());
            }
            bail!("Imported DLL changed while copying into the local library");
        }
    }

    if let Some(existing) = index.entries.iter().find(|e| e.id == inspected.sha256) {
        return Ok(existing.clone());
    }

    let entry = DlssLibraryEntry {
        id: inspected.sha256,
        kind: inspected.kind,
        file_name: inspected.file_name,
        version: inspected.version,
        size: inspected.size,
        imported_at_unix: unix_now(),
        source_label: source_label.to_string(),
    };
    index.entries.push(entry.clone());
    save_library(index_path, &mut index)?;
    Ok(entry)
}

/// Count how many per-game DLSS manifests under `journals_root` still reference
/// library blob `sha256`. Blocking.
pub(crate) fn count_manifest_references(journals_root: &Path, sha256: &str) -> usize {
    let Ok(runners) = std::fs::read_dir(journals_root) else {
        return 0;
    };
    let mut count = 0usize;
    for runner in runners.flatten() {
        if !runner.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = runner.file_name();
        if name.eq_ignore_ascii_case("library") || name.eq_ignore_ascii_case("backups") {
            continue;
        }
        let Ok(files) = std::fs::read_dir(runner.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(Some(m)) = journal::load(&path)
                && m.kind == GraphicsMod::Dlss
                && m.files.iter().any(|f| f.sha256 == sha256)
            {
                count += 1;
            }
        }
    }
    count
}

/// Remove an entry from the local DLSS library if no installed game manifest
/// currently references it. Blocking.
pub fn remove_library_entry(
    library_dir: &Path,
    index_path: &Path,
    journals_root: &Path,
    sha256: &str,
) -> Result<()> {
    let blob = library_blob_path(library_dir, sha256)?;
    let in_use = count_manifest_references(journals_root, sha256);
    if in_use > 0 {
        bail!(ReshadeError::DlssInUse { games: in_use });
    }
    let mut index = load_library(index_path)?;
    index.entries.retain(|e| e.id != sha256);
    save_library(index_path, &mut index)?;
    match std::fs::remove_file(&blob) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("Could not remove {}", blob.display())),
    }
}
