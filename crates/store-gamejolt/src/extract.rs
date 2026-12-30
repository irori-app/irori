//! Unpacking downloaded Game Jolt archives (`.zip`, `.tar.*`, `.7z`, `.rar`,
//! `.dmg`, or standalone files) via [`irori_depot::archive`].

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_depot::archive::{
    self, ArchiveFormat, Compression, DmgCopyMode, DmgOptions, ExtractOptions, ExtractOutcome,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Zip,
    Tar,
    TarGz,
    TarXz,
    TarBz2,
    SevenZip,
    Rar,
    Dmg,
    Plain,
    Unsupported,
}

pub(crate) fn classify(name: &str) -> Kind {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".rar") {
        return Kind::Rar;
    }
    if lower.ends_with(".pkg") || lower.ends_with(".mpkg") {
        return Kind::Unsupported;
    }
    match archive::classify_name(name) {
        Some(ArchiveFormat::Zip) => Kind::Zip,
        Some(ArchiveFormat::Tar(Compression::None)) => Kind::Tar,
        Some(ArchiveFormat::Tar(Compression::Gzip)) => Kind::TarGz,
        Some(ArchiveFormat::Tar(Compression::Xz)) => Kind::TarXz,
        Some(ArchiveFormat::Tar(Compression::Bzip2)) => Kind::TarBz2,
        Some(ArchiveFormat::SevenZip) => Kind::SevenZip,
        Some(ArchiveFormat::Dmg) => Kind::Dmg,
        _ => Kind::Plain,
    }
}

pub(crate) fn unpack(
    archive_path: &Path,
    name: &str,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let format = match classify(name) {
        Kind::Zip => ArchiveFormat::Zip,
        Kind::Tar => ArchiveFormat::Tar(Compression::None),
        Kind::TarGz => ArchiveFormat::Tar(Compression::Gzip),
        Kind::TarXz => ArchiveFormat::Tar(Compression::Xz),
        Kind::TarBz2 => ArchiveFormat::Tar(Compression::Bzip2),
        Kind::Plain => {
            let file = Path::new(name)
                .file_name()
                .filter(|f| !f.is_empty())
                .context("the download has no file name")?;
            let target = dest.join(file);
            std::fs::copy(archive_path, &target)
                .with_context(|| format!("copying to {}", target.display()))?;
            return Ok(());
        }
        Kind::SevenZip | Kind::Rar | Kind::Dmg => {
            bail!("{name} is unpacked by the install pipeline")
        }
        Kind::Unsupported => bail!(
            "{name} is a kind of file Irori cannot unpack yet. Download it from the game's Game Jolt page instead."
        ),
    };
    match archive::extract(
        archive_path,
        Some(format),
        dest,
        ExtractOptions::default(),
        cancel,
    )? {
        ExtractOutcome::Done => Ok(()),
        ExtractOutcome::Cancelled => bail!("cancelled"),
    }
}

pub(crate) async fn unpack_dmg(dmg: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let mount = dest.with_file_name(format!(
        ".{}.dmg-mount",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    match archive::unpack_dmg(
        dmg,
        dest,
        &mount,
        DmgOptions {
            copy_mode: DmgCopyMode::AllVisible,
            accept_license: false,
        },
        cancel,
    )
    .await?
    {
        ExtractOutcome::Done => Ok(()),
        ExtractOutcome::Cancelled => bail!("cancelled"),
    }
}
