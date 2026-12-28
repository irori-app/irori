//! Unpacking mod archives: zip and 7-Zip via [`irori_depot::archive`], and rar
//! through a program that can read it (`unrar`, `7z` or `bsdtar`; on Windows
//! also the `tar.exe` Windows ships, which is bsdtar).

mod rar;

use std::fs::File;
use std::io;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_depot::archive::{self, ArchiveFormat, ExtractOptions, ExtractOutcome, SymlinkPolicy};

#[cfg(test)]
pub(crate) use rar::rar_names_for_test;
pub use rar::{
    PasswordRequired, can_unpack_rar, can_unpack_rar_async, extract_rar_checked,
    is_password_required, seven_zip_command, seven_zip_command_for,
};

/// The archive or standalone package formats a mod may come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    SevenZip,
    Rar,
    /// A standalone mod package (`.nrm`, `.otr`, `.o2r`) that must stay intact
    /// instead of being unpacked even when it starts with ZIP magic bytes.
    Package,
}

/// The format of `path`, checking standalone recompilation packages before
/// archive magic bytes and falling back to file extension.
pub fn kind(path: &Path) -> Option<Kind> {
    if crate::recomp::is_standalone_package(path) {
        return Some(Kind::Package);
    }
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
pub const EXTENSIONS: &[&str] = &["zip", "7z", "rar", "nrm", "otr", "o2r"];

/// Unpack `archive` into the empty folder `dest` (or copy standalone packages
/// intact without extracting them).
pub async fn extract(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let Some(kind) = kind(archive) else {
        bail!(
            "{} is not a zip, 7z, rar, nrm, otr or o2r file",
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
        Kind::Package => {
            let (a, d, c) = (archive.to_path_buf(), dest.to_path_buf(), cancel.clone());
            blocking(move || copy_package(&a, &d, &c)).await
        }
    }
}

fn copy_package(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let raw_name = archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let safe_name = irori_core::paths::sanitize(&raw_name);
    let target = dest.join(&safe_name);
    let mut partial_name = target.file_name().unwrap_or_default().to_os_string();
    partial_name.push(crate::fsutil::PARTIAL_SUFFIX);
    let partial = target.with_file_name(partial_name);

    let copy_res = (|| -> Result<()> {
        let mut src =
            File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
        let mut dst =
            File::create(&partial).with_context(|| format!("creating {}", partial.display()))?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            let n = io::Read::read(&mut src, &mut buf)
                .with_context(|| format!("reading {}", archive.display()))?;
            if n == 0 {
                break;
            }
            io::Write::write_all(&mut dst, buf.get(..n).unwrap_or_default())
                .with_context(|| format!("writing {}", partial.display()))?;
        }
        io::Write::flush(&mut dst).with_context(|| format!("flushing {}", partial.display()))?;
        drop(dst);
        std::fs::rename(&partial, &target)
            .with_context(|| format!("putting {} in place", target.display()))?;
        Ok(())
    })();

    if copy_res.is_err()
        && let Err(e) = std::fs::remove_file(&partial)
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("cleaning temporary {}: {e}", partial.display());
    }
    copy_res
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

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            for (name, body) in entries {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(body).unwrap();
            }
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[tokio::test]
    async fn standalone_recomp_packages_with_zip_magic_stay_intact() {
        let tmp = tempfile::tempdir().unwrap();
        let payload = zip_bytes(&[("mod.toml", b"id = \"test\""), ("mod.elf", b"elfdata")]);
        assert!(payload.starts_with(b"PK\x03\x04"));

        for file_name in ["cool_mod.nrm", "HD_PACK.OTR", "assets.o2r"] {
            let pkg = tmp.path().join(file_name);
            std::fs::write(&pkg, &payload).unwrap();

            assert_eq!(kind(&pkg), Some(Kind::Package), "{file_name}");

            let out = tmp.path().join(format!("out_{file_name}"));
            extract(&pkg, &out, &CancellationToken::new())
                .await
                .unwrap();

            let copied = out.join(file_name);
            assert!(copied.is_file(), "expected intact package {file_name}");
            assert_eq!(std::fs::read(&copied).unwrap(), payload);
            // Must NOT have unpacked internal ZIP entries.
            assert!(!out.join("mod.toml").exists());
            assert!(!out.join("mod.elf").exists());
        }
    }

    #[tokio::test]
    async fn package_copy_respects_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        let pkg = tmp.path().join("cancelled.nrm");
        std::fs::write(&pkg, b"PK\x03\x04payload").unwrap();

        let out = tmp.path().join("out_cancel");
        let cancel = CancellationToken::new();
        cancel.cancel();

        let err = extract(&pkg, &out, &cancel).await.unwrap_err();
        assert!(format!("{err:#}").contains("cancelled"));
        assert!(!out.join("cancelled.nrm").exists());
        assert!(!out.join("cancelled.nrm.irori-partial").exists());
    }

    #[tokio::test]
    async fn zip_wrapping_version_folder_and_nrm_extracts_and_routes_to_mods() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("zelda64recomp");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("Zelda64Recompiled"), b"bin").unwrap();

        let nrm_bytes = zip_bytes(&[("mod.toml", b"id = \"my_mod\"")]);
        let zip_path = tmp.path().join("MyMod_v1.zip");
        std::fs::write(
            &zip_path,
            zip_bytes(&[
                ("MyMod_v1/my_mod.nrm", &nrm_bytes),
                ("MyMod_v1/README.txt", b"readme"),
            ]),
        )
        .unwrap();

        assert_eq!(kind(&zip_path), Some(Kind::Zip));

        let unpacked = tmp.path().join("unpacked");
        extract(&zip_path, &unpacked, &CancellationToken::new())
            .await
            .unwrap();

        let content = crate::layout::content_root(&unpacked, &game);
        let prefix = crate::layout::target_prefix(&content, &game);
        assert_eq!(prefix, "mods");

        let tree = tmp.path().join("tree");
        let moved = crate::layout::import(&content, &tree, &game, |rel| {
            Some(crate::layout::prefixed(&prefix, rel))
        })
        .unwrap();
        assert_eq!(moved, 2);
        assert_eq!(
            std::fs::read(tree.join("mods/my_mod.nrm")).unwrap(),
            nrm_bytes
        );
        assert!(tree.join("mods/README.txt").is_file());
    }

    #[test]
    fn extensions_include_recomp_packages() {
        for ext in ["zip", "7z", "rar", "nrm", "otr", "o2r"] {
            assert!(EXTENSIONS.contains(&ext), "missing {ext}");
        }
    }
}
