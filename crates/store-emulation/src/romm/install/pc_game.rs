//! Downloading a game of RomM's Windows platform: always into a new folder of
//! its own, always unpacked, since Windows cannot run a program inside an
//! archive the way emulators read zipped ROMs.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::Outcome;
use irori_depot::archive::{self, ArchiveFormat};
use irori_romm_api::{DownloadProgress, Rom, RommError};
use irori_settings_schema::OpContext;

use super::{
    cleanup_dir_best_effort, download_multi_files, folder_rom, remove_file_best_effort,
    staging_dir_for,
};
use crate::romm::RommMeta;
use crate::romm::fs::{collect_regular_files, emit_progress, extract_into, safe_component};
use crate::romm::sync::map_authenticated_error;
use crate::{EmulationStore, RomEntry};

/// Whether RomM names the game's file as an archive.
pub(crate) fn is_archive_name(entry: &RomEntry) -> bool {
    entry
        .romm
        .as_ref()
        .is_some_and(|m| archive::classify_name(m.fs_name.trim()).is_some())
}

/// Download `entry` into `<base>/<title>/` and return that folder, or `None`
/// when cancelled. An existing folder of that name is never touched: it may be
/// another store's copy of the game.
pub(crate) async fn download(
    store: &EmulationStore,
    entry: &RomEntry,
    base: &Path,
    ctx: &OpContext,
) -> Result<Option<PathBuf>> {
    let romm = entry
        .romm
        .as_ref()
        .context("Entry is not managed by RomM")?;
    if romm.fs_name.trim().to_ascii_lowercase().ends_with(".rar") {
        bail!("Irori can't unpack .rar files. Repack the game as .zip or .7z on the RomM server.");
    }
    if ctx.cancel.is_cancelled() {
        return Ok(None);
    }
    let client = store.romm.build_client()?;
    let staging = staging_dir_for(romm, base);
    tokio::fs::create_dir_all(&staging)
        .await
        .with_context(|| format!("creating {}", staging.display()))?;

    let detail = folder_rom::rom_detail(&client, romm.rom_id, ctx).await;
    let fetched = match &detail {
        // A PC game keeps every file: unlike a ROM's, its `manual` or
        // `soundtrack` folder may be one the game reads.
        Some(rom) if rom.files.len() > 1 => {
            download_multi_files(&client, rom, romm.remote_size_bytes, &staging, ctx).await
        }
        _ => {
            let name = detail.as_ref().and_then(folder_rom::single_file_name);
            download_content(&client, romm, name, base, &staging, ctx).await
        }
    };
    let ready = match fetched {
        Ok(true) => unpack_lone_archive(&staging, ctx).await,
        other => other,
    };
    match ready {
        Ok(true) => {}
        // A cancelled download keeps its partial files, to resume later.
        Ok(false) => return Ok(None),
        Err(err) => {
            cleanup_dir_best_effort(&staging).await;
            return Err(err);
        }
    }

    let folder = safe_component(&entry.title, &format!("romm-{}", romm.rom_id));
    let (from, base) = (staging.clone(), base.to_path_buf());
    let moved = irori_core::task::spawn_blocking(move || {
        archive::unwrap_single_top_dir(&from)?;
        let dir = free_dir(&base, &folder);
        std::fs::rename(&from, &dir)
            .with_context(|| format!("moving the game to {}", dir.display()))?;
        Ok::<_, anyhow::Error>(dir)
    })
    .await
    .context("moving the downloaded game stopped")?;
    if moved.is_err() {
        cleanup_dir_best_effort(&staging).await;
    }
    moved.map(Some)
}

/// `<base>/<name>`, or the first free `<base>/<name> (n)`.
fn free_dir(base: &Path, name: &str) -> PathBuf {
    let mut dir = base.join(name);
    let mut n = 2u32;
    while dir.symlink_metadata().is_ok() {
        dir = base.join(format!("{name} ({n})"));
        n += 1;
    }
    dir
}

/// Fetch the game's content in one download and leave it in `staging`,
/// unpacked when it is an archive. Returns `false` when cancelled.
async fn download_content(
    client: &irori_romm_api::Client,
    romm: &RommMeta,
    known_name: Option<String>,
    base: &Path,
    staging: &Path,
    ctx: &OpContext,
) -> Result<bool> {
    let part = base.join(format!(".irori-romm-{}.part", romm.rom_id));
    let api_path = Rom {
        id: romm.rom_id,
        fs_name: romm.fs_name.clone(),
        ..Default::default()
    }
    .content_api_path();
    (ctx.step)("Downloading game from RomM");
    let (progress, cancel) = (ctx.progress.clone(), ctx.cancel.clone());
    let served_name = match client
        .download_file(
            &api_path,
            &part,
            romm.remote_size_bytes,
            true,
            move |p: DownloadProgress| emit_progress(&progress, p.downloaded_bytes, p.total_bytes),
            move || cancel.is_cancelled(),
        )
        .await
    {
        Ok(outcome) => outcome.file_name,
        Err(RommError::Cancelled) => return Ok(false),
        Err(err) => {
            return Err(map_authenticated_error(err)).context("Downloading game from RomM");
        }
    };

    let (archive_path, dest, op) = (part.clone(), staging.to_path_buf(), ctx.clone());
    let unpacked =
        irori_core::task::spawn_blocking(move || match unpackable_format(&archive_path) {
            Some(format) => extract_into(&archive_path, format, &dest, &op).map(Some),
            None => Ok(None),
        })
        .await
        .context("extracting the game stopped")?;
    match unpacked {
        Ok(Some(Outcome::Done)) => {
            remove_file_best_effort(&part).await;
            Ok(true)
        }
        Ok(Some(Outcome::Abort)) => {
            cleanup_dir_best_effort(staging).await;
            Ok(false)
        }
        Ok(Some(Outcome::Error(message))) => {
            remove_file_best_effort(&part).await;
            bail!("{message}")
        }
        Ok(None) => {
            let fallback = format!("game-{}.bin", romm.rom_id);
            let name = known_name
                .or(served_name)
                .unwrap_or_else(|| romm.fs_name.clone());
            let target = staging.join(safe_component(&name, &fallback));
            tokio::fs::rename(&part, &target)
                .await
                .with_context(|| format!("moving downloaded file to {}", target.display()))?;
            Ok(true)
        }
        Err(err) => {
            remove_file_best_effort(&part).await;
            Err(err)
        }
    }
}

fn unpackable_format(path: &Path) -> Option<ArchiveFormat> {
    archive::detect_format(path).ok().flatten().filter(|f| {
        matches!(
            f,
            ArchiveFormat::Zip | ArchiveFormat::SevenZip | ArchiveFormat::Tar(_)
        )
    })
}

/// A game kept in a RomM folder can be an archive beside its screenshots or
/// soundtrack. With no program around, unpack the only archive in place.
/// Returns `false` when cancelled.
async fn unpack_lone_archive(staging: &Path, ctx: &OpContext) -> Result<bool> {
    let (dir, op) = (staging.to_path_buf(), ctx.clone());
    let outcome = irori_core::task::spawn_blocking(move || {
        let (files, _) = collect_regular_files(&dir);
        let is_program = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        if files.iter().any(is_program) {
            return Ok(Outcome::Done);
        }
        let mut archives = files
            .iter()
            .filter(|p| p.parent() == Some(dir.as_path()))
            .filter_map(|p| Some((p, unpackable_format(p)?)));
        let (Some((path, format)), None) = (archives.next(), archives.next()) else {
            return Ok(Outcome::Done);
        };
        let outcome = extract_into(path, format, &dir, &op)?;
        if outcome == Outcome::Done {
            std::fs::remove_file(path).with_context(|| format!("removing {}", path.display()))?;
        }
        Ok::<_, anyhow::Error>(outcome)
    })
    .await
    .context("extracting the game stopped")??;
    match outcome {
        Outcome::Done => Ok(true),
        Outcome::Abort => {
            cleanup_dir_best_effort(staging).await;
            Ok(false)
        }
        Outcome::Error(message) => bail!("{message}"),
    }
}
