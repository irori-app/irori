//! An ffmpeg for Windows, downloaded when the user asks for one. Windows
//! has no package manager most people use for it, so the game page offers
//! this when a trailer can't play. The build is one of those ffmpeg.org's
//! download page points to (BtbN's FFmpeg-Builds on GitHub, LGPL, static):
//! its `latest` release keeps stable file names, so nothing is looked up
//! through GitHub's API, and it publishes `checksums.sha256`, which the
//! download must match before anything is unpacked. Only `ffmpeg.exe` is
//! taken out of the archive, into `super::ffmpeg::managed_dir`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::install::ignore_progress;
use irori_core::process::CancellationToken;
use irori_depot::archive::{self, ArchiveFormat};
use irori_runtime::download::{self, DigestKind};

/// The release the builds are downloaded from.
pub const SOURCE: &str = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest";
/// The project's page, named to the user before downloading.
pub const SOURCE_PAGE: &str = "https://github.com/BtbN/FFmpeg-Builds";

/// The archive for a Windows computer of `arch` (Rust's names), if the
/// project builds one.
fn archive_name(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("ffmpeg-master-latest-win64-lgpl.zip"),
        "aarch64" => Some("ffmpeg-master-latest-winarm64-lgpl.zip"),
        _ => None,
    }
}

/// Whether Irori offers to download ffmpeg on this computer.
pub(crate) fn offered() -> bool {
    cfg!(windows) && archive_name(std::env::consts::ARCH).is_some()
}

/// What the download would be, for the question asked before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub file: String,
    /// Bytes, when the server says.
    pub size: Option<u64>,
    pub source: &'static str,
}

/// The download for this computer from `base` ([`SOURCE`]), with its size.
pub(crate) async fn offer(base: &str) -> Result<Offer> {
    let file = archive_name(std::env::consts::ARCH)
        .context("There is no ffmpeg build for this kind of computer")?;
    let url = format!("{}/{file}", base.trim_end_matches('/'));
    let size = irori_core::http::client()
        .head(&url)
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success())
        .and_then(|r| r.content_length())
        .filter(|n| *n > 0);
    Ok(Offer {
        file: file.to_string(),
        size,
        source: SOURCE_PAGE,
    })
}

/// Download `file` from `base`, check it against the release's SHA-256 and
/// put its `ffmpeg.exe` at `dest/ffmpeg.exe`. Nothing is left behind when
/// any step fails.
pub(crate) async fn install(
    base: &str,
    file: &str,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let base = base.trim_end_matches('/');
    let sums = download::get_text(&format!("{base}/checksums.sha256"))
        .await
        .context("Couldn't read the ffmpeg build's checksums")?;
    let Some(expected) = download::parse_checksum(&sums, file, DigestKind::Sha256) else {
        bail!("The ffmpeg build's checksums don't list {file}");
    };
    let archive = dest.join(".download").join(file);
    let got = download::download_hashed(
        &format!("{base}/{file}"),
        &archive,
        &ignore_progress(),
        cancel,
        DigestKind::Sha256,
    )
    .await
    .context("Couldn't download ffmpeg")?;
    let program = dest.join("ffmpeg.exe");
    let result = if download::checksum_matches(&expected, &got.digest) {
        let (archive, program, cancel) = (archive.clone(), program.clone(), cancel.clone());
        irori_core::task::spawn_blocking(move || extract_program(&archive, &program, &cancel))
            .await?
    } else {
        Err(anyhow::anyhow!(
            "The downloaded ffmpeg doesn't match its checksum, so it wasn't used"
        ))
    };
    let _ = irori_core::fs_guard::remove_dir_all_async(dest.join(".download")).await;
    result.map(|()| program)
}

/// Take `bin/ffmpeg.exe` out of the zip at `archive` into `program`. The
/// entry's own path never names where it goes, so the archive can't write
/// anywhere else.
fn extract_program(archive: &Path, program: &Path, cancel: &CancellationToken) -> Result<()> {
    let outcome = archive::extract_single_entry(
        archive,
        ArchiveFormat::Zip,
        program,
        512 << 20,
        false,
        cancel,
        |name| name == "bin/ffmpeg.exe" || name.ends_with("/bin/ffmpeg.exe"),
    )
    .context("Couldn't unpack ffmpeg")?;
    if outcome.is_cancelled() {
        bail!("ffmpeg install was cancelled");
    }
    Ok(())
}

#[cfg(test)]
#[path = "ffmpeg_download_tests.rs"]
mod tests;
