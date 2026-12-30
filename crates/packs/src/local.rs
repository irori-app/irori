//! Content-based routing for both local pickers. Classification is never a
//! grant to execute an extension. Its own inspector and consent still apply.

use std::fs::{self, File};
use std::io::{Cursor, ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use irori_core_io::{archive_guard::zip_entry_path, fs_guard};

use crate::{
    InstalledPack, MAX_ARCHIVE_ENTRIES, MAX_PACK_UNPACKED_BYTES, PackManifest, PacksService,
    ValidationProfile, ValidationReport, archive, build_pack_archive,
    convert::MAX_LEGACY_THEME_BYTES, convert_legacy_theme_json, inspect_pack_archive_bytes,
    sha256_hex, validate_pack_dir, write_converted_pack,
};

/// No on-disk candidate is retained while a dialog is open.
#[derive(Debug)]
pub enum LocalReview {
    Extension(PathBuf),
    NeedsFixes {
        path: PathBuf,
        folder: bool,
        report: ValidationReport,
    },
    Pack(Arc<ReviewedPack>),
}

/// Only the exact archive that passed inspection can be committed.
#[derive(Debug)]
pub struct ReviewedPack {
    archive: Vec<u8>,
    manifest: PackManifest,
    legacy: bool,
}

impl ReviewedPack {
    pub fn manifest(&self) -> &PackManifest {
        &self.manifest
    }

    pub fn converted(&self) -> bool {
        self.legacy
    }

    /// Reject conflicts before review. Installation repeats this check just
    /// before promotion, since another import might have finished meanwhile.
    pub fn ensure_available(&self, service: &PacksService) -> Result<()> {
        check_available(&service.packs_root().join(&self.manifest.id))
    }

    pub fn install(&self, service: &PacksService) -> Result<InstalledPack> {
        service.update_inventory(|| {
            archive::install_reader(
                Cursor::new(self.archive.as_slice()),
                self.archive.len() as u64,
                service.packs_root(),
                false,
                None,
            )
        })
    }
}

pub(crate) fn check_available(dest: &Path) -> Result<()> {
    match fs::symlink_metadata(dest) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => bail!("pack ID already installed or in use"),
    }
}

fn extension(pack: bool, ext: bool) -> Result<bool> {
    match (pack, ext) {
        (true, false) => Ok(false),
        (false, true) => Ok(true),
        (true, true) => bail!("conflicting manifest.json and extension.json at root"),
        (false, false) => bail!("expected manifest.json or extension.json at root"),
    }
}

fn has_manifest(dir: &Path, name: &str) -> Result<bool> {
    match fs::symlink_metadata(dir.join(name)) {
        Ok(meta) => {
            ensure!(meta.is_file(), "{name} must be a regular file");
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn extension_zip(bytes: &[u8]) -> Result<bool> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("invalid addon archive")?;
    ensure!(zip.len() <= MAX_ARCHIVE_ENTRIES, "too many archive entries");
    ensure!(
        !zip.metadata().has_duplicate_names(),
        "duplicate archive entries"
    );
    let (mut pack, mut ext) = (false, false);
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        ensure!(!entry.is_symlink(), "linked archive entry");
        let raw = entry.name().ok();
        let rel = zip_entry_path(entry.enclosed_name(), raw.as_deref())
            .context("unsafe archive entry")?;
        if !entry.is_dir() {
            pack |= rel == Path::new("manifest.json");
            ext |= rel == Path::new("extension.json");
        }
    }
    extension(pack, ext)
}

fn read_source(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(meta.is_file(), "expected a regular addon file");
    ensure!(
        meta.len() <= MAX_PACK_UNPACKED_BYTES,
        "addon file too large"
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_PACK_UNPACKED_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_PACK_UNPACKED_BYTES,
        "addon file too large"
    );
    Ok(bytes)
}

enum CopySource<'a> {
    Folder(&'a Path),
    Legacy(&'a [u8]),
}

fn build_copy(input: CopySource<'_>) -> Result<Vec<u8>> {
    let stage = std::env::temp_dir().join(format!("irori-import-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&stage)?;
    let result = (|| {
        let converted = stage.join("converted");
        let source = match input {
            CopySource::Folder(path) => path,
            CopySource::Legacy(bytes) => {
                ensure!(
                    bytes.len() <= MAX_LEGACY_THEME_BYTES,
                    "legacy theme too large"
                );
                let id = format!("imported.theme-{:.16}", sha256_hex(bytes));
                let copy = convert_legacy_theme_json(std::str::from_utf8(bytes)?, Some(&id))?;
                write_converted_pack(&copy, &converted)?;
                converted.as_path()
            }
        };
        let out = stage.join("pack.zip");
        build_pack_archive(source, &out)?;
        read_source(&out)
    })();
    if let Err(e) = fs_guard::remove_dir_all(&stage) {
        tracing::warn!("failed cleaning temporary addon copy: {e:#}");
    }
    result
}

/// Inspect a folder, a selected root manifest, an archive, or a legacy Big
/// Screen document off the UI thread. Suffixes do not select an installer.
pub fn review_local_source(input: &Path) -> Result<LocalReview> {
    let meta = fs::symlink_metadata(input)?;
    ensure!(
        meta.is_file() || meta.is_dir(),
        "expected a regular addon file or folder"
    );
    let path = if meta.is_file()
        && matches!(
            input.file_name().and_then(|n| n.to_str()),
            Some("manifest.json" | "extension.json")
        ) {
        input
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    } else {
        input
    };
    let folder = fs::symlink_metadata(path)?.is_dir();
    ensure!(
        folder || path == input,
        "manifest parent must be a regular folder"
    );
    let mut legacy = false;
    let archive = if folder {
        if extension(
            has_manifest(path, "manifest.json")?,
            has_manifest(path, "extension.json")?,
        )? {
            return Ok(LocalReview::Extension(path.into()));
        }
        let report = validate_pack_dir(path, ValidationProfile::HubStrict);
        if !report.is_ok() {
            return Ok(LocalReview::NeedsFixes {
                path: path.into(),
                folder,
                report,
            });
        }
        build_copy(CopySource::Folder(path))?
    } else {
        let bytes = read_source(path)?;
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
            legacy = true;
            build_copy(CopySource::Legacy(&bytes))?
        } else if extension_zip(&bytes)? {
            return Ok(LocalReview::Extension(path.into()));
        } else {
            bytes
        }
    };
    let report = archive::validate_reader(
        Cursor::new(&archive),
        archive.len() as u64,
        ValidationProfile::HubStrict,
    )?;
    if !report.is_ok() {
        return Ok(LocalReview::NeedsFixes {
            path: path.into(),
            folder,
            report,
        });
    }
    let manifest = inspect_pack_archive_bytes(&archive)?;
    Ok(LocalReview::Pack(Arc::new(ReviewedPack {
        archive,
        manifest,
        legacy,
    })))
}
