//! Unpacking a downloaded engine build into its install folder: zip, 7-Zip,
//! tar archives (gzip, xz, zstd, bzip2), macOS disk images and single
//! programs (AppImages). Delegates archive extraction to [`irori_depot::archive`].

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::install::ignore_progress;
use irori_core::process::CancellationToken;
use irori_depot::archive::{self, ArchiveFormat, DmgCopyMode, DmgOptions, ExtractOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    SevenZip,
    Tar,
    Dmg,
    /// A program on its own (an AppImage, a portable `.exe`).
    Plain,
}

pub fn classify(name: &str) -> Kind {
    match archive::classify_name(name) {
        Some(ArchiveFormat::Zip) => Kind::Zip,
        Some(ArchiveFormat::SevenZip) => Kind::SevenZip,
        Some(ArchiveFormat::Tar(_)) => Kind::Tar,
        Some(ArchiveFormat::Dmg) => Kind::Dmg,
        Some(ArchiveFormat::Gzip) | None => Kind::Plain,
    }
}

/// Unpack `archive`, named `name`, into `dest` (which must not exist yet).
/// Disk images need [`unpack_dmg`] instead.
pub fn unpack(archive: &Path, name: &str, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    match classify(name) {
        Kind::Zip => {
            let outcome = archive::extract(
                archive,
                Some(ArchiveFormat::Zip),
                dest,
                ExtractOptions::default(),
                cancel,
            )?;
            if outcome.is_cancelled() {
                return Err(irori_runtime::download::Cancelled.into());
            }
            Ok(())
        }
        Kind::SevenZip => {
            let outcome = archive::extract(
                archive,
                Some(ArchiveFormat::SevenZip),
                dest,
                ExtractOptions {
                    mark_7z_executables: true,
                    ..Default::default()
                },
                cancel,
            )?;
            if outcome.is_cancelled() {
                return Err(irori_runtime::download::Cancelled.into());
            }
            Ok(())
        }
        Kind::Tar => {
            irori_runtime::download::extract_tar(archive, dest, 0, ignore_progress(), cancel)
        }
        Kind::Dmg => bail!("disk images are unpacked with unpack_dmg"),
        Kind::Plain => {
            let file = Path::new(name)
                .file_name()
                .filter(|f| !f.is_empty())
                .context("the download has no file name")?;
            let target = dest.join(file);
            std::fs::copy(archive, &target)
                .with_context(|| format!("copying to {}", target.display()))?;
            make_executable(&target)
        }
    }
}

/// Set the executable bit (no-op on Windows).
pub fn make_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut perms = std::fs::metadata(path)?.permissions();
        perms.set_mode(perms.mode() | 0o755);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Copy the app bundles of a macOS disk image into `dest`.
pub async fn unpack_dmg(image: &Path, dest: &Path, scratch: &Path) -> Result<()> {
    let mount = scratch.join("mount");
    let cancel = CancellationToken::new();
    let _ = archive::unpack_dmg(
        image,
        dest,
        &mount,
        DmgOptions {
            copy_mode: DmgCopyMode::AppsOnly,
            accept_license: true,
        },
        &cancel,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write as _;

    use super::*;

    #[test]
    fn classifies_by_name() {
        assert_eq!(classify("RetroArch.7z"), Kind::SevenZip);
        assert_eq!(classify("x.tar.xz"), Kind::Tar);
        assert_eq!(classify("DuckStation-x64.AppImage"), Kind::Plain);
        assert_eq!(classify("PPSSPP_macOS.dmg"), Kind::Dmg);
        assert_eq!(classify("a.ZIP"), Kind::Zip);
    }

    #[test]
    fn unzips_and_copies_programs() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            zip.start_file("emu/emu.exe", opts).unwrap();
            zip.write_all(b"MZ").unwrap();
            zip.finish().unwrap();
        }
        let cancel = CancellationToken::new();
        let dest = dir.path().join("out");
        unpack(&zip_path, "a.zip", &dest, &cancel).unwrap();
        assert_eq!(std::fs::read(dest.join("emu/emu.exe")).unwrap(), b"MZ");

        let app = dir.path().join("download");
        std::fs::write(&app, b"\x7fELF").unwrap();
        let dest = dir.path().join("plain");
        unpack(&app, "Emu-x64.AppImage", &dest, &cancel).unwrap();
        assert!(irori_core::util::is_executable(
            &dest.join("Emu-x64.AppImage")
        ));
    }

    #[cfg(unix)]
    fn zip_of_links(path: &Path, links: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, target) in links {
            zip.add_symlink(*name, *target, opts).unwrap();
        }
        zip.start_file("x/evil", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"evil").unwrap();
        zip.finish().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn bundle_links_stay_and_links_cannot_lead_out() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let archive = dir.path().join("a.zip");

        zip_of_links(&archive, &[("A.app/Frameworks/y", "../z")]);
        let dest = dir.path().join("fine");
        unpack(&archive, "a.zip", &dest, &cancel).unwrap();
        assert!(dest.join("A.app/Frameworks/y").is_symlink());

        for links in [
            &[("x", "../../outside")][..],
            &[("x", "/etc")][..],
            &[("a/b/l", "../.."), ("x", "a/b/l/..")][..],
        ] {
            zip_of_links(&archive, links);
            let dest = dir.path().join("deep/er/out");
            assert!(
                unpack(&archive, "a.zip", &dest, &cancel).is_err(),
                "{links:?}"
            );
            assert!(!dir.path().join("deep/er/evil").exists());
            irori_core::fs_guard::remove_dir_all(dir.path().join("deep")).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn mark_programs_executable_marks_real_executables_and_skips_shared_libraries() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.path().join(name);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&p, bytes).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            p
        };

        let elf_deep = write("a/b/c/game_bin", b"\x7fELF\x02\x01\x01\x00");
        let macho = write("mac_game", &[0xCF, 0xFA, 0xED, 0xFE, 0, 0, 0, 0]);
        let shebang = write("launch", b"#!/bin/sh\necho hi\n");
        let sh_script = write("start.sh", b"echo hi\n");
        let appimage = write("Game.AppImage", b"not-elf-yet");
        let so_plain = write("lib/libsteam_api.so", b"\x7fELF\x02\x01\x01\x00");
        let so_ver = write("lib/libSDL2-2.0.so.0.3000.0", b"\x7fELF\x02\x01\x01\x00");
        let dylib = write("lib/libfoo.dylib", &[0xCF, 0xFA, 0xED, 0xFE]);
        let java_class = write("Main.class", &[0xCA, 0xFE, 0xBA, 0xBE]);
        let readme = write("README", b"plain text");
        let too_deep = write("a/b/c/d/e/deep_elf", b"\x7fELF");

        archive::mark_programs_executable(dir.path());

        assert!(irori_core::util::is_executable(&elf_deep));
        assert!(irori_core::util::is_executable(&macho));
        assert!(irori_core::util::is_executable(&shebang));
        assert!(irori_core::util::is_executable(&sh_script));
        assert!(irori_core::util::is_executable(&appimage));
        assert!(!irori_core::util::is_executable(&so_plain));
        assert!(!irori_core::util::is_executable(&so_ver));
        assert!(!irori_core::util::is_executable(&dylib));
        assert!(!irori_core::util::is_executable(&java_class));
        assert!(!irori_core::util::is_executable(&readme));
        assert!(!irori_core::util::is_executable(&too_deep));
    }
}
