//! Safe HD texture pack installer: 2x free disk-space check, cancellable
//! streamed download, SHA-1 verification, traversal-safe `.zip`/`.7z`/folder
//! extraction via `irori-depot::archive`, `.irori-texture-pack.json` marker
//! creation, automatic INI flag activation, and 1-click removal.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_depot::archive::{self, ArchiveFormat, ExtractOptions};
use irori_depot::hash::{Algorithm, Hasher};

use super::{
    EmulatorTextureTarget, GameTextureContext, InstalledTexturePack, MARKER_FILE,
    RemoteTexturePack, TextureInstallProgress, TextureStage, enable_emulator_ini, resolve_target,
};
use crate::cheats::atomic_write_text;
use crate::cheevos::Roots;
use crate::discovery::Installation;

/// Verify at least `2x` `required_bytes` are free on the target filesystem.
pub fn ensure_disk_space(target_dir: &Path, required_bytes: u64) -> Result<()> {
    if required_bytes == 0 {
        return Ok(());
    }
    let existing = nearest_existing_ancestor(target_dir)?;
    let free = fs4::available_space(&existing)
        .with_context(|| format!("checking free space on {}", existing.display()))?;
    let need = required_bytes.saturating_mul(2);
    if free < need {
        bail!(
            "not enough free disk space: need at least {} MB free (2x archive size), only {} MB available",
            need / (1024 * 1024),
            free / (1024 * 1024)
        );
    }
    Ok(())
}

fn nearest_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut cur = path.to_path_buf();
    while !cur.exists() {
        if !cur.pop() {
            bail!("cannot resolve existing ancestor for {}", path.display());
        }
    }
    Ok(cur)
}

struct PackMeta<'a> {
    id: &'a str,
    name: &'a str,
    sha1: Option<String>,
    source: &'a str,
}

/// Download, SHA-1 verify, extract, and activate a remote texture pack.
pub async fn install_remote_pack(
    ctx: &GameTextureContext,
    emu_install: &Installation,
    roots: &Roots,
    pack: &RemoteTexturePack,
    scratch_dir: &Path,
    (client, cancel): (&reqwest::Client, &CancellationToken),
    on_progress: &(dyn Fn(TextureInstallProgress) + Send + Sync),
) -> Result<InstalledTexturePack> {
    let (serial, target) = resolve_target(ctx, emu_install, roots)?;
    on_progress(TextureInstallProgress {
        stage: TextureStage::CheckingSpace,
        downloaded: 0,
        total: (pack.size_bytes > 0).then_some(pack.size_bytes),
    });
    ensure_disk_space(&target.textures_root, pack.size_bytes)?;

    std::fs::create_dir_all(scratch_dir)
        .with_context(|| format!("creating scratch dir {}", scratch_dir.display()))?;
    let dl_path = scratch_dir.join(format!(
        "irori-tex-{}-{}",
        uuid::Uuid::new_v4(),
        Path::new(&pack.archive_name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("pack.zip")
    ));

    let dl_res = download_streamed(
        &pack.download_url,
        &dl_path,
        pack.size_bytes,
        client,
        cancel,
        on_progress,
    )
    .await;
    let (downloaded_bytes, sha1_hex) = match dl_res {
        Ok(v) => v,
        Err(e) => {
            std::fs::remove_file(&dl_path).ok();
            return Err(e);
        }
    };

    on_progress(TextureInstallProgress {
        stage: TextureStage::Verifying,
        downloaded: downloaded_bytes,
        total: Some(downloaded_bytes),
    });
    if let Some(expected) = pack.sha1.as_deref()
        && !sha1_hex.eq_ignore_ascii_case(expected.trim())
    {
        std::fs::remove_file(&dl_path).ok();
        bail!(
            "SHA-1 mismatch for {}: expected {}, got {}",
            pack.name,
            expected,
            sha1_hex
        );
    }

    on_progress(TextureInstallProgress {
        stage: TextureStage::Extracting,
        downloaded: downloaded_bytes,
        total: Some(downloaded_bytes),
    });
    let installed = extract_into_target(
        (&dl_path, &pack.archive_name),
        &serial,
        &target,
        PackMeta {
            id: &pack.id,
            name: &pack.name,
            sha1: Some(sha1_hex),
            source: &pack.source,
        },
        cancel,
        || {
            on_progress(TextureInstallProgress {
                stage: TextureStage::EnablingIni,
                downloaded: downloaded_bytes,
                total: Some(downloaded_bytes),
            })
        },
    );
    std::fs::remove_file(&dl_path).ok();
    installed
}

/// Install a local `.zip`, `.7z`, or uncompressed folder texture pack in 1 click.
pub fn install_local_pack(
    ctx: &GameTextureContext,
    emu_install: &Installation,
    roots: &Roots,
    source: &Path,
    cancel: &CancellationToken,
) -> Result<InstalledTexturePack> {
    if !source.exists() {
        bail!("selected texture pack does not exist: {}", source.display());
    }
    let (serial, target) = resolve_target(ctx, emu_install, roots)?;
    let size = if source.is_file() {
        std::fs::metadata(source).map(|m| m.len()).unwrap_or(0)
    } else {
        dir_size(source)
    };
    ensure_disk_space(&target.textures_root, size)?;

    let name = source
        .file_stem()
        .or_else(|| source.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("Local Texture Pack")
        .to_owned();
    let id = format!("local:{name}");

    if source.is_dir() {
        install_from_folder(source, &serial, &target, &id, &name, cancel)
    } else {
        let fname = source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("pack.zip");
        extract_into_target(
            (source, fname),
            &serial,
            &target,
            PackMeta {
                id: &id,
                name: &name,
                sha1: None,
                source: "local",
            },
            cancel,
            || {},
        )
    }
}

/// Remove an Irori-installed texture pack in 1 click after verifying its marker
/// and parent containment.
pub fn remove_installed_pack(
    ctx: &GameTextureContext,
    emu_install: &Installation,
    roots: &Roots,
) -> Result<()> {
    let (_, target) = resolve_target(ctx, emu_install, roots)?;
    if !managed_pack(&target.game_dir) {
        bail!(
            "no Irori-managed texture pack marker found in {}",
            target.game_dir.display()
        );
    }
    if !target.game_dir.starts_with(&target.textures_root)
        || target.game_dir == target.textures_root
    {
        bail!("refusing to remove directory outside emulator texture root");
    }
    irori_core_io::fs_guard::remove_dir_all(&target.game_dir)
        .with_context(|| format!("removing {}", target.game_dir.display()))
}

async fn download_streamed(
    url: &str,
    dest: &Path,
    expected_size: u64,
    client: &reqwest::Client,
    cancel: &CancellationToken,
    on_progress: &(dyn Fn(TextureInstallProgress) + Send + Sync),
) -> Result<(u64, String)> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .context("starting texture pack download")?
        .error_for_status()
        .context("texture pack download HTTP error")?;
    let total = resp
        .content_length()
        .or_else(|| (expected_size > 0).then_some(expected_size));
    let mut file =
        std::fs::File::create(dest).with_context(|| format!("creating {}", dest.display()))?;
    let mut hasher = Hasher::new(Algorithm::Sha1, 20);
    let mut downloaded: u64 = 0;

    while let Some(chunk) = resp.chunk().await.context("reading texture pack chunk")? {
        if cancel.is_cancelled() {
            bail!("texture pack download cancelled");
        }
        file.write_all(&chunk)
            .with_context(|| format!("writing {}", dest.display()))?;
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        on_progress(TextureInstallProgress {
            stage: TextureStage::Downloading,
            downloaded,
            total,
        });
    }
    file.sync_all().ok();
    Ok((downloaded, hex::encode(hasher.finish())))
}

fn extract_into_target(
    (archive_path, archive_name): (&Path, &str),
    serial: &str,
    target: &EmulatorTextureTarget,
    meta: PackMeta<'_>,
    cancel: &CancellationToken,
    on_activation: impl FnOnce(),
) -> Result<InstalledTexturePack> {
    let fmt = match archive::classify_name(archive_name) {
        Some(ArchiveFormat::Zip) => ArchiveFormat::Zip,
        Some(ArchiveFormat::SevenZip) => ArchiveFormat::SevenZip,
        _ => bail!("unsupported texture pack archive '{archive_name}' (expected .zip or .7z)"),
    };
    std::fs::create_dir_all(&target.textures_root)
        .with_context(|| format!("creating {}", target.textures_root.display()))?;
    let stage_dir = target
        .textures_root
        .join(format!(".irori-stage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&stage_dir)?;

    let res = archive::extract(
        archive_path,
        Some(fmt),
        &stage_dir,
        ExtractOptions::default(),
        cancel,
    );
    let outcome = match res {
        Ok(o) => o,
        Err(e) => {
            irori_core_io::fs_guard::remove_dir_all(&stage_dir).ok();
            return Err(e);
        }
    };
    if outcome.is_cancelled() {
        irori_core_io::fs_guard::remove_dir_all(&stage_dir).ok();
        bail!("texture pack extraction cancelled");
    }

    let payload_root = unwrap_single_serial_dir(&stage_dir, serial);
    let install_res = finalize_staged_dir(&payload_root, target, meta, cancel, on_activation);
    irori_core_io::fs_guard::remove_dir_all(&stage_dir).ok();
    install_res
}

fn install_from_folder(
    src: &Path,
    serial: &str,
    target: &EmulatorTextureTarget,
    id: &str,
    name: &str,
    cancel: &CancellationToken,
) -> Result<InstalledTexturePack> {
    std::fs::create_dir_all(&target.textures_root)?;
    let stage_dir = target
        .textures_root
        .join(format!(".irori-stage-{}", uuid::Uuid::new_v4()));
    let payload_src = unwrap_single_serial_dir(src, serial);
    if target
        .textures_root
        .canonicalize()?
        .starts_with(payload_src.canonicalize()?)
    {
        bail!("select the texture pack folder, not a parent of the emulator texture directory");
    }
    if let Err(e) = copy_dir_safe(&payload_src, &stage_dir, cancel) {
        irori_core_io::fs_guard::remove_dir_all(&stage_dir).ok();
        return Err(e);
    }
    let res = finalize_staged_dir(
        &stage_dir,
        target,
        PackMeta {
            id,
            name,
            sha1: None,
            source: "local",
        },
        cancel,
        || {},
    );
    irori_core_io::fs_guard::remove_dir_all(&stage_dir).ok();
    res
}

// Staging and backup folders are siblings on the same volume. A failure to
// rename must never fall back to copying files over a live installation.
fn finalize_staged_dir(
    staged: &Path,
    target: &EmulatorTextureTarget,
    meta: PackMeta<'_>,
    cancel: &CancellationToken,
    on_activation: impl FnOnce(),
) -> Result<InstalledTexturePack> {
    let size_bytes = dir_size(staged);
    if size_bytes == 0 {
        bail!("empty texture pack");
    }
    let info = InstalledTexturePack {
        id: meta.id.to_owned(),
        name: meta.name.to_owned(),
        size_bytes,
        sha1: meta.sha1,
        source: meta.source.to_owned(),
        installed_dir: target.game_dir.clone(),
    };
    let json = serde_json::to_string_pretty(&info)?;
    atomic_write_text(&staged.join(MARKER_FILE), &json)?;
    let live = &target.game_dir;
    if cancel.is_cancelled() {
        bail!("texture pack installation cancelled");
    }
    let backup = if live.try_exists()? {
        if live.is_symlink()
            || !live.is_dir()
            || (std::fs::read_dir(live)?.next().transpose()?.is_some() && !managed_pack(live))
        {
            bail!(
                "refusing to replace unmanaged textures in {}",
                live.display()
            );
        }
        let prev = target
            .textures_root
            .join(format!(".irori-previous-{}", uuid::Uuid::new_v4()));
        std::fs::rename(live, &prev)?;
        Some(prev)
    } else {
        None
    };
    let install = (|| -> Result<()> {
        std::fs::rename(staged, live)?;
        on_activation();
        let activation = if cancel.is_cancelled() {
            Err(anyhow::anyhow!("texture pack installation cancelled"))
        } else {
            enable_emulator_ini(target)
        };
        if activation.is_err() {
            std::fs::rename(live, staged)
                .with_context(|| format!("rolling back failed install in {}", live.display()))?;
        }
        activation
    })();
    if let Some(prev) = backup {
        if let Err(error) = &install {
            std::fs::rename(&prev, live).with_context(|| {
                format!(
                    "install failed ({error:#}), previous textures retained at {}",
                    prev.display()
                )
            })?;
        } else if let Err(error) = irori_core_io::fs_guard::remove_dir_all(&prev) {
            tracing::warn!(?error, ?prev, "could not clean up previous texture pack");
        }
    }
    install?;
    Ok(info)
}

fn managed_pack(dir: &Path) -> bool {
    !dir.is_symlink()
        && !dir.join(MARKER_FILE).is_symlink()
        && super::read_installed_marker(dir).is_some_and(|pack| pack.installed_dir == dir)
}

fn unwrap_single_serial_dir(dir: &Path, serial: &str) -> PathBuf {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let entries: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.starts_with('.'))
        })
        .collect();
    if entries.len() == 1 && entries[0].is_dir() {
        let only = &entries[0];
        let want_no_dash = serial.to_ascii_uppercase().replace('-', "");
        let name_no_dash = only
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_uppercase()
            .replace('-', "");
        if name_no_dash == want_no_dash {
            return only.clone();
        }
    }
    dir.to_path_buf()
}

fn copy_dir_safe(src: &Path, dst: &Path, cancel: &CancellationToken) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for ent in std::fs::read_dir(src)? {
        if cancel.is_cancelled() {
            bail!("texture pack copy cancelled");
        }
        let ent = ent?;
        let ty = ent.file_type()?;
        if ty.is_symlink() {
            continue;
        }
        let from = ent.path();
        let to = dst.join(ent.file_name());
        if ty.is_dir() {
            copy_dir_safe(&from, &to, cancel)?;
        } else if ty.is_file() {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut sum: u64 = 0;
    for ent in rd.flatten() {
        let Ok(ty) = ent.file_type() else { continue };
        if ty.is_symlink() {
            continue;
        }
        if ty.is_dir() {
            sum = sum.saturating_add(dir_size(&ent.path()));
        } else if let Ok(meta) = ent.metadata() {
            sum = sum.saturating_add(meta.len());
        }
    }
    sum
}
