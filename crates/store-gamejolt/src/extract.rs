//! Unpacking downloaded Game Jolt archives (`.zip`, `.tar.*`, `.7z`, `.rar`,
//! `.dmg`, or standalone files) while refusing path traversal and unsafe links.

use std::fs::File;
use std::io::{self, BufReader};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::process::CancellationToken;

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
    let name = name.to_ascii_lowercase();
    let ends = |exts: &[&str]| exts.iter().any(|e| name.ends_with(e));
    if ends(&[".zip"]) {
        Kind::Zip
    } else if ends(&[".tar.gz", ".tgz"]) {
        Kind::TarGz
    } else if ends(&[".tar.xz", ".txz"]) {
        Kind::TarXz
    } else if ends(&[".tar.bz2", ".tbz2", ".tbz"]) {
        Kind::TarBz2
    } else if ends(&[".tar"]) {
        Kind::Tar
    } else if ends(&[".7z"]) {
        Kind::SevenZip
    } else if ends(&[".rar"]) {
        Kind::Rar
    } else if ends(&[".dmg"]) {
        Kind::Dmg
    } else if ends(&[".pkg", ".mpkg"]) {
        Kind::Unsupported
    } else {
        Kind::Plain
    }
}

pub(crate) fn unpack(
    archive: &Path,
    name: &str,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    let open = || {
        File::open(archive)
            .map(BufReader::new)
            .with_context(|| format!("opening {}", archive.display()))
    };
    match classify(name) {
        Kind::Zip => unzip(archive, dest, cancel),
        Kind::Tar => untar(open()?, dest, cancel),
        Kind::TarGz => untar(flate2::read::GzDecoder::new(open()?), dest, cancel),
        Kind::TarXz => untar(xz2::read::XzDecoder::new(open()?), dest, cancel),
        Kind::TarBz2 => untar(bzip2::read::BzDecoder::new(open()?), dest, cancel),
        Kind::Plain => {
            let file = Path::new(name)
                .file_name()
                .filter(|f| !f.is_empty())
                .context("the download has no file name")?;
            let target = dest.join(file);
            std::fs::copy(archive, &target)
                .with_context(|| format!("copying to {}", target.display()))?;
            Ok(())
        }
        Kind::SevenZip | Kind::Rar | Kind::Dmg => {
            bail!("{name} is unpacked by the install pipeline")
        }
        Kind::Unsupported => bail!(
            "{name} is a kind of file Irori cannot unpack yet. Download it from the game's Game Jolt page instead."
        ),
    }
}

#[cfg(target_os = "macos")]
pub(crate) async fn unpack_dmg(dmg: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    use irori_core::process::{CommandSpec, RunOptions, run};
    tokio::fs::create_dir_all(dest)
        .await
        .with_context(|| format!("creating {}", dest.display()))?;
    let mount = dest.with_file_name(format!(
        ".{}.dmg-mount",
        dest.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = tokio::fs::create_dir_all(&mount).await;
    let attach = CommandSpec::new("hdiutil")
        .arg("attach")
        .args(["-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
        .arg(&mount)
        .arg(dmg);
    run(&attach, RunOptions::default().cancel(cancel.clone()))
        .await?
        .check()
        .context("the disk image could not be opened")?;
    let copied = copy_mounted(&mount, dest, cancel).await;
    let detach = CommandSpec::new("hdiutil")
        .arg("detach")
        .arg(&mount)
        .arg("-force");
    if let Err(e) = run(&detach, RunOptions::default()).await {
        tracing::warn!("unmounting {}: {e:#}", mount.display());
    }
    let _ = tokio::fs::remove_dir(&mount).await;
    copied
}

#[cfg(target_os = "macos")]
async fn copy_mounted(mount: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    use irori_core::process::{CommandSpec, RunOptions, run};
    let mut entries = tokio::fs::read_dir(mount)
        .await
        .context("the disk image could not be read")?;
    let mut copied = 0;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        let kind = entry.file_type().await?;
        if name.to_string_lossy().starts_with('.') || kind.is_symlink() {
            continue;
        }
        let ditto = CommandSpec::new("ditto")
            .arg(entry.path())
            .arg(dest.join(&name));
        run(&ditto, RunOptions::default().cancel(cancel.clone()))
            .await?
            .check()
            .with_context(|| format!("copying {}", name.to_string_lossy()))?;
        copied += 1;
    }
    if copied == 0 {
        bail!("the disk image is empty");
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(crate) async fn unpack_dmg(dmg: &Path, _: &Path, _: &CancellationToken) -> Result<()> {
    bail!(
        "{} is a macOS disk image, which only a Mac can open. Choose another build of the game.",
        dmg.file_name().unwrap_or_default().to_string_lossy()
    )
}

fn unzip(archive: &Path, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).context("the zip file is damaged")?;
    for i in 0..zip.len() {
        if cancel.is_cancelled() {
            bail!("cancelled");
        }
        let mut entry = zip.by_index(i).context("the zip file is damaged")?;
        let Some(rel) = entry.enclosed_name() else {
            bail!(
                "the zip file holds an unsafe path: {}",
                entry.name().unwrap_or_default()
            );
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = File::create(&out).with_context(|| format!("writing {}", out.display()))?;
        io::copy(&mut entry, &mut f).with_context(|| format!("unpacking {}", out.display()))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(
                &out,
                std::fs::Permissions::from_mode((mode & 0o777) | 0o600),
            )?;
        }
    }
    Ok(())
}

fn untar(reader: impl io::Read, dest: &Path, cancel: &CancellationToken) -> Result<()> {
    let mut tar = tar::Archive::new(reader);
    for entry in tar.entries().context("the archive is damaged")? {
        if cancel.is_cancelled() {
            bail!("cancelled");
        }
        let mut entry = entry.context("the archive is damaged")?;
        let path = entry
            .path()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if entry.header().entry_type().is_symlink() {
            let rel = entry.path().context("the archive is damaged")?.into_owned();
            let link = entry
                .link_name()
                .context("the archive is damaged")?
                .context("the archive holds a link without a target")?
                .into_owned();
            if !irori_core::archive_guard::check_symlink(dest, &rel, &link)? {
                continue;
            }
        }
        if !entry
            .unpack_in(dest)
            .with_context(|| format!("unpacking {path}"))?
        {
            bail!("the archive holds an unsafe path: {path}");
        }
    }
    Ok(())
}
