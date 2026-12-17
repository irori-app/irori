//! Unpacking mod archives: zip and 7-Zip via [`irori_depot::archive`], and rar
//! through a program that can read it (`unrar`, `7z` or `bsdtar`; on Windows
//! also the `tar.exe` Windows ships, which is bsdtar).

mod rar;

use std::fs::File;
use std::io;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;
use irori_depot::archive::{self, ArchiveFormat, ExtractOptions, ExtractOutcome, SymlinkPolicy};

#[cfg(test)]
pub(crate) use rar::rar_names_for_test;
pub use rar::{
    PasswordRequired, can_unpack_rar, can_unpack_rar_async, extract_rar_checked,
    is_password_required, seven_zip_command, seven_zip_command_for,
};

/// The archive formats a mod may come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    SevenZip,
    Rar,
}

/// The format of `path`, by its content and else its name.
pub fn kind(path: &Path) -> Option<Kind> {
    let mut magic = [0u8; 8];
    let read = File::open(path)
        .and_then(|mut f| io::Read::read(&mut f, &mut magic))
        .unwrap_or(0);
    let magic = magic.get(..read).unwrap_or_default();
    if magic.starts_with(b"PK\x03\x04") || magic.starts_with(b"PK\x05\x06") {
        return Some(Kind::Zip);
    }
    if magic.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Some(Kind::SevenZip);
    }
    if magic.starts_with(b"Rar!\x1a\x07") {
        return Some(Kind::Rar);
    }
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    match name.rsplit_once('.')?.1 {
        "zip" => Some(Kind::Zip),
        "7z" => Some(Kind::SevenZip),
        "rar" => Some(Kind::Rar),
        _ => None,
    }
}

/// File names the picker offers.
pub const EXTENSIONS: &[&str] = &["zip", "7z", "rar"];

/// Unpack `archive` into the empty folder `dest`.
pub async fn extract(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let Some(kind) = kind(archive) else {
        bail!(
            "{} is not a zip, 7z or rar archive",
            archive.file_name().unwrap_or_default().to_string_lossy()
        );
    };
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    match kind {
        Kind::Zip => {
            let (a, d, c) = (archive.to_path_buf(), dest.to_path_buf(), cancel.clone());
            blocking(move || unzip(&a, &d, &c)).await
        }
        Kind::SevenZip => {
            let (a, d, c) = (archive.to_path_buf(), dest.to_path_buf(), cancel.clone());
            blocking(move || un7z(&a, &d, &c)).await
        }
        Kind::Rar => extract_rar_checked(archive, dest, cancel).await,
    }
}

pub(super) async fn blocking(f: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
    irori_core::task::spawn_blocking(f)
        .await
        .context("unpacking stopped")?
}

pub(super) fn cancelled() -> anyhow::Error {
    anyhow::anyhow!("cancelled")
}

pub(crate) fn unzip(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let opts = ExtractOptions {
        normalize_backslashes: true,
        symlinks: SymlinkPolicy::Skip,
        normalize_unix_modes: false,
        ..Default::default()
    };
    match archive::extract(archive, Some(ArchiveFormat::Zip), dest, opts, cancel)? {
        ExtractOutcome::Done => Ok(()),
        ExtractOutcome::Cancelled => Err(cancelled()),
    }
}

fn un7z(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let opts = ExtractOptions {
        normalize_backslashes: true,
        symlinks: SymlinkPolicy::Skip,
        normalize_unix_modes: false,
        ..Default::default()
    };
    match archive::extract(archive, Some(ArchiveFormat::SevenZip), dest, opts, cancel)? {
        ExtractOutcome::Done => Ok(()),
        ExtractOutcome::Cancelled => Err(cancelled()),
    }
}
