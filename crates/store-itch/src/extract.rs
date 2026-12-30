//! Unpacking a downloaded itch.io upload into its install folder via
//! [`irori_depot::archive`].

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_depot::archive::{
    self, ArchiveFormat, Compression, DmgCopyMode, DmgOptions, ExtractOptions, ExtractOutcome,
};

/// How a downloaded file is unpacked, judged by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Zip,
    Tar,
    TarGz,
    TarXz,
    TarBz2,
    /// Unpacked by `irori_mods::archive`.
    SevenZip,
    Rar,
    /// A macOS disk image, mounted and copied out.
    Dmg,
    /// Copied as it is.
    Plain,
    /// Installer packages Irori doesn't run.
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

/// Unpack `archive` (named `name` on itch.io) into `dest`.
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
            "{name} is a kind of file Irori cannot unpack yet. Download it from the game's itch.io page instead."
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

/// Copy what disk image `dmg` holds (an `.app`, its files) into `dest`.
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

#[cfg(test)]
pub(crate) mod tests {
    use std::fs::File;
    use std::io::{self, Write as _};

    use super::*;

    /// A zip with the given `(path, content)` entries.
    pub(crate) fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            for (name, data) in entries {
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .unix_permissions(0o755);
                zip.start_file(*name, options).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    #[test]
    fn unpacks_zip_and_tar_and_copies_plain_files() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let zip = dir.path().join("dl.zip");
        std::fs::write(
            &zip,
            zip_bytes(&[("Game/game.exe", b"MZ"), ("Game/data/a.pak", b"1")]),
        )
        .unwrap();
        let dest = dir.path().join("zip");
        unpack(&zip, "game.zip", &dest, &cancel).unwrap();
        assert_eq!(std::fs::read(dest.join("Game/game.exe")).unwrap(), b"MZ");
        assert_eq!(std::fs::read(dest.join("Game/data/a.pak")).unwrap(), b"1");

        let tgz = dir.path().join("dl.tgz");
        {
            let enc =
                flate2::write::GzEncoder::new(File::create(&tgz).unwrap(), Default::default());
            let mut tar = tar::Builder::new(enc);
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, "game/run.x86_64", &b"\x7fELF"[..])
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let dest = dir.path().join("tar");
        unpack(&tgz, "game-linux.tar.gz", &dest, &cancel).unwrap();
        assert_eq!(
            std::fs::read(dest.join("game/run.x86_64")).unwrap(),
            b"\x7fELF"
        );

        let plain = dir.path().join("dl.bin");
        std::fs::write(&plain, b"AppImage").unwrap();
        let dest = dir.path().join("plain");
        unpack(&plain, "Game-x86_64.AppImage", &dest, &cancel).unwrap();
        assert!(dest.join("Game-x86_64.AppImage").is_file());

        assert!(unpack(&plain, "game.pkg", &dir.path().join("pkg"), &cancel).is_err());
    }

    #[test]
    fn archive_kinds_by_name() {
        assert_eq!(classify("Game.7z"), Kind::SevenZip);
        assert_eq!(classify("game-win.RAR"), Kind::Rar);
        assert_eq!(classify("Game-mac.dmg"), Kind::Dmg);
        assert_eq!(classify("Game.pkg"), Kind::Unsupported);
        assert_eq!(classify("game-setup.msi"), Kind::Plain, "a setup program");
        assert_eq!(classify("game.tar.xz"), Kind::TarXz);
    }

    #[test]
    fn refuses_entries_outside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("evil.zip");
        std::fs::write(&zip, zip_bytes(&[("../outside.txt", b"x")])).unwrap();
        let dest = dir.path().join("dest");
        assert!(unpack(&zip, "evil.zip", &dest, &CancellationToken::new()).is_err());
        assert!(!dir.path().join("outside.txt").exists());
    }
}
