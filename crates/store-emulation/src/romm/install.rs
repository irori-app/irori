//! RomM ROM installation (single-file streaming with resume, multi-file, ZIP
//! fallback, and optional per-platform unpacking of single `.zip` ROMs) and
//! uninstall lifecycle.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{InstallInfo, InstallPlatform, InstallRequest, Outcome, RemoveArgs};
use irori_core_io::{archive_guard, fs_guard};
use irori_romm_api::{Client, DownloadProgress, Rom, RomFile, RommError};
use irori_settings_schema::OpContext;

use crate::romm::RommMeta;
use crate::romm::fs::{
    InstalledLayout, detect_multi_file_layout, emit_progress, extract_zip_into_staging,
    safe_component, uninstall_local, validate_rom_file_rel_path,
};
use crate::romm::sync::map_authenticated_error;
use crate::{EmulationStore, RomEntry};

mod folder_rom;

/// Build [`InstallInfo`] for a RomM entry before starting a download,
/// offering the platform's own download folder (if any) as the default.
pub(crate) fn install_info(
    store: &EmulationStore,
    entry: &RomEntry,
    platform: InstallPlatform,
) -> Result<InstallInfo> {
    let romm = entry
        .romm
        .as_ref()
        .context("Entry is not managed by RomM")?;
    Ok(InstallInfo {
        app_name: entry.app_name.clone(),
        title: entry.title.clone(),
        platform,
        download_size: romm.remote_size_bytes,
        disk_size: romm.remote_size_bytes,
        is_native: true,
        default_install_dir: store.romm.platform_download_folder(romm.platform_id),
        ..Default::default()
    })
}

/// Pick `(root, destination)` for a download. A platform folder is used
/// as-is when the request targets it (or names no folder); any other folder
/// gets the usual `<system>/` subfolder so unrelated systems never mix.
pub(super) fn download_dirs(
    request_path: &Path,
    platform_folder: Option<PathBuf>,
    global_folder: impl FnOnce() -> PathBuf,
    system_id: &str,
) -> (PathBuf, PathBuf) {
    if let Some(folder) = platform_folder
        && (request_path.as_os_str().is_empty()
            || irori_core::paths::same_dir(request_path, &folder))
    {
        return (folder.clone(), folder);
    }
    let base = if request_path.as_os_str().is_empty() {
        global_folder()
    } else {
        request_path.to_path_buf()
    };
    let dest = base.join(safe_component(system_id, "rom"));
    (base, dest)
}

/// Whether a single-file RomM entry is a `.zip` archive, checking
/// `fs_extension` (with or without a leading dot) and falling back to
/// `fs_name` when the server omits `fs_extension`.
pub(super) fn is_zip_rom(fs_extension: &str, fs_name: &str) -> bool {
    let ext = fs_extension.trim().trim_start_matches('.');
    if !ext.is_empty() {
        return ext.eq_ignore_ascii_case("zip");
    }
    Path::new(fs_name.trim())
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// Download and install a RomM entry into the folder picked by [`download_dirs`].
pub(crate) async fn install(
    store: &EmulationStore,
    entry: &RomEntry,
    request: &InstallRequest,
    ctx: OpContext,
) -> Result<Outcome> {
    if ctx.cancel.is_cancelled() {
        return Ok(Outcome::Abort);
    }
    let romm = entry
        .romm
        .as_ref()
        .context("Entry is not managed by RomM")?;
    let client = store.romm.build_client()?;

    let (base_dir, dest_dir) = download_dirs(
        &request.path,
        store.romm.platform_download_folder(romm.platform_id),
        || (store.settings)().effective_romm_download_folder(),
        &entry.system,
    );
    tokio::fs::create_dir_all(&dest_dir)
        .await
        .with_context(|| format!("creating {}", dest_dir.display()))?;

    let unpack_zip = !romm.multi
        && is_zip_rom(&romm.fs_extension, &romm.fs_name)
        && store.romm.platform_auto_extract(romm.platform_id);
    let installed = if romm.multi {
        install_into_own_folder(
            store,
            &client,
            entry,
            romm,
            &dest_dir,
            &ctx,
            FolderSource::RommFiles(None),
        )
        .await?
    } else if unpack_zip {
        install_into_own_folder(
            store,
            &client,
            entry,
            romm,
            &dest_dir,
            &ctx,
            FolderSource::SingleZip,
        )
        .await?
    } else {
        install_from_file_list(store, &client, entry, romm, &dest_dir, &ctx).await?
    };

    let Some(installed) = installed else {
        return Ok(Outcome::Abort);
    };

    store
        .romm
        .update_catalog(|catalog| {
            if let Some(target) = catalog
                .entries
                .iter_mut()
                .find(|e| e.app_name == entry.app_name)
            {
                target.path = installed.primary_path;
                target.discs = installed.discs;
                target.size = installed.total_size;
                target.root = base_dir;
                if let Some(meta) = target.romm.as_mut() {
                    meta.installed = true;
                    meta.installed_files = installed.installed_files;
                    meta.owned_dir = installed.owned_dir;
                }
            }
        })
        .await?;
    store.republish();
    Ok(Outcome::Done)
}

/// Uninstall a RomM entry:
/// - `args.delete_files && romm.installed`: delete only the local downloaded
///   copy, keeping the entry in the library as reinstallable.
/// - `!args.delete_files`: remove the entry from the RomM catalog and record
///   its `rom_id` in `excluded_ids` so future syncs keep it excluded, keeping
///   the entry in `excluded_entries` for the removed-games list.
pub(crate) async fn uninstall(
    store: &EmulationStore,
    entry: &RomEntry,
    args: RemoveArgs,
) -> Result<()> {
    let romm = entry
        .romm
        .as_ref()
        .context("Entry is not managed by RomM")?;

    if args.delete_files {
        if !romm.installed {
            return Ok(());
        }
        let entry_clone = entry.clone();
        let app = (store.settings)();
        irori_core::task::spawn_blocking(move || uninstall_local(&entry_clone, &app))
            .await
            .context("removing downloaded RomM files stopped")??;
        {
            let mut catalog = store.romm.catalog.write();
            if let Some(target) = catalog
                .entries
                .iter_mut()
                .find(|e| e.app_name == entry.app_name)
            {
                target.path = PathBuf::new();
                target.discs.clear();
                target.size = 0;
                if let Some(meta) = target.romm.as_mut() {
                    meta.installed = false;
                    meta.installed_files.clear();
                    meta.owned_dir = None;
                }
            }
        }
        store.romm.save_catalog().await?;
        store.republish();
        return Ok(());
    }

    let rom_id = romm.rom_id;
    {
        let mut catalog = store.romm.catalog.write();
        catalog.entries.retain(|e| e.app_name != entry.app_name);
        catalog.excluded_ids.insert(rom_id);
        catalog
            .excluded_entries
            .retain(|e| e.romm.as_ref().is_none_or(|m| m.rom_id != rom_id));
        catalog.excluded_entries.push(entry.clone());
    }
    store.romm.save_catalog().await?;
    store.republish();
    Ok(())
}

/// Download a ROM's content once. RomM sends the file itself, named in
/// `Content-Disposition`, or a ZIP when the ROM has several files, which is
/// unpacked into the game's own folder. `known_name` is the file's name from
/// RomM's file list, when that was read.
async fn install_single_file(
    store: &EmulationStore,
    client: &Client,
    entry: &RomEntry,
    romm: &RommMeta,
    dest_dir: &Path,
    ctx: &OpContext,
    known_name: Option<String>,
) -> Result<Option<InstalledLayout>> {
    let raw_name = if !romm.fs_name.trim().is_empty() {
        romm.fs_name.as_str()
    } else {
        entry.title.as_str()
    };
    let safe_name = safe_component(raw_name, &format!("rom-{}.bin", romm.rom_id));
    let part_path = dest_dir.join(format!(".{safe_name}.part"));

    let rom_stub = Rom {
        id: romm.rom_id,
        fs_name: romm.fs_name.clone(),
        ..Default::default()
    };
    let api_path = rom_stub.content_api_path();

    (ctx.step)("Downloading ROM from RomM");
    let progress_cb = ctx.progress.clone();
    let cancel_token = ctx.cancel.clone();
    let download = client
        .download_file(
            &api_path,
            &part_path,
            romm.remote_size_bytes,
            true,
            move |p: DownloadProgress| {
                emit_progress(&progress_cb, p.downloaded_bytes, p.total_bytes);
            },
            move || cancel_token.is_cancelled(),
        )
        .await;

    let served_name = match download {
        Ok(outcome) => outcome.file_name,
        Err(RommError::Cancelled) => return Ok(None),
        Err(err) => return Err(map_authenticated_error(err)).context("Downloading ROM from RomM"),
    };

    if folder_rom::served_as_zip(served_name.as_deref(), romm) {
        // RomM zips a ROM made of several files; unpack it like one.
        return unpack_into_own_folder(store, entry, romm, dest_dir, ctx, &part_path).await;
    }
    let final_name = known_name.or(served_name).map_or_else(
        || safe_name.clone(),
        |name| safe_component(&name, &safe_name),
    );
    let final_path = dest_dir.join(&final_name);

    tokio::fs::rename(&part_path, &final_path)
        .await
        .with_context(|| format!("moving downloaded ROM into {}", final_path.display()))?;

    let size = tokio::fs::metadata(&final_path)
        .await
        .map(|m| m.len())
        .unwrap_or(romm.remote_size_bytes);

    Ok(Some(InstalledLayout {
        primary_path: final_path.clone(),
        discs: Vec::new(),
        total_size: size,
        installed_files: vec![final_path],
        owned_dir: None,
    }))
}

/// Install a ROM the catalog does not mark as multi-file. RomM's file list
/// decides its shape (see [`folder_rom`]): several files go into the game's
/// own folder one by one, one file keeps its real name. Without the list,
/// what the download turns out to be decides instead.
async fn install_from_file_list(
    store: &EmulationStore,
    client: &Client,
    entry: &RomEntry,
    romm: &RommMeta,
    dest_dir: &Path,
    ctx: &OpContext,
) -> Result<Option<InstalledLayout>> {
    match folder_rom::rom_detail(client, romm.rom_id, ctx).await {
        Some(detail) if detail.files.len() > 1 => {
            install_into_own_folder(
                store,
                client,
                entry,
                romm,
                dest_dir,
                ctx,
                FolderSource::RommFiles(Some(Box::new(detail))),
            )
            .await
        }
        detail => {
            let known_name = detail.as_ref().and_then(folder_rom::single_file_name);
            install_single_file(store, client, entry, romm, dest_dir, ctx, known_name).await
        }
    }
}

/// Where the files of a game installed into its own folder come from.
enum FolderSource {
    /// A multi-file ROM: its file list from RomM (already fetched, or
    /// `None` to fetch it), or RomM's ZIP of it when the server lists no
    /// files.
    RommFiles(Option<Box<Rom>>),
    /// A single `.zip` ROM unpacked because its platform has auto-extract on.
    SingleZip,
}

/// Install a game into `<dest_dir>/<game folder>/`, either from its RomM
/// file list or by downloading one ZIP and extracting it, then detect the
/// file to launch inside the folder.
async fn install_into_own_folder(
    store: &EmulationStore,
    client: &Client,
    entry: &RomEntry,
    romm: &RommMeta,
    dest_dir: &Path,
    ctx: &OpContext,
    source: FolderSource,
) -> Result<Option<InstalledLayout>> {
    // A single ZIP needs no file list: its own content URL is the archive.
    let mut detail = if let FolderSource::RommFiles(Some(detail)) = source {
        *detail
    } else if matches!(source, FolderSource::SingleZip) {
        Rom::default()
    } else {
        (ctx.step)("Fetching ROM file list from RomM");
        client
            .rom_detail(romm.rom_id)
            .await
            .map_err(map_authenticated_error)
            .context("Fetching multi-file ROM details from RomM")?
    };

    folder_rom::drop_extra_files(&mut detail.files);

    let staging_dir = staging_dir_for(romm, dest_dir);

    if !detail.files.is_empty() {
        tokio::fs::create_dir_all(&staging_dir)
            .await
            .with_context(|| format!("creating {}", staging_dir.display()))?;
        let outcome =
            download_multi_files(client, &detail, romm.remote_size_bytes, &staging_dir, ctx).await;
        match outcome {
            Ok(true) => {}
            Ok(false) => return Ok(None),
            Err(err) => {
                cleanup_dir_best_effort(&staging_dir).await;
                return Err(err);
            }
        }
    } else {
        let zip_part = dest_dir.join(format!(".irori-romm-{}.zip.part", romm.rom_id));
        let api_path = if !detail.fs_name.trim().is_empty() {
            detail.content_api_path()
        } else {
            let stub = Rom {
                id: romm.rom_id,
                fs_name: romm.fs_name.clone(),
                ..Default::default()
            };
            stub.content_api_path()
        };

        (ctx.step)("Downloading ROM archive from RomM");
        let progress_cb = ctx.progress.clone();
        let cancel_token = ctx.cancel.clone();
        let dl = client
            .download_file(
                &api_path,
                &zip_part,
                romm.remote_size_bytes,
                true,
                move |p: DownloadProgress| {
                    emit_progress(&progress_cb, p.downloaded_bytes, p.total_bytes);
                },
                move || cancel_token.is_cancelled(),
            )
            .await;
        match dl {
            Ok(_) => {}
            Err(RommError::Cancelled) => return Ok(None),
            Err(err) => {
                return Err(map_authenticated_error(err))
                    .context("Downloading ROM archive from RomM");
            }
        }

        if !extract_downloaded_zip(&zip_part, &staging_dir, ctx).await? {
            return Ok(None);
        }
    }

    move_into_owned_dir(store, entry, romm, dest_dir, &staging_dir)
        .await
        .map(Some)
}

/// `<dest_dir>/.irori-romm-staging-<id>`, where a folder install is built.
fn staging_dir_for(romm: &RommMeta, dest_dir: &Path) -> PathBuf {
    dest_dir.join(format!(".irori-romm-staging-{}", romm.rom_id))
}

/// Unpack a ZIP RomM served for a ROM that looked like one file, then move
/// it into the game's own folder like any multi-file install.
async fn unpack_into_own_folder(
    store: &EmulationStore,
    entry: &RomEntry,
    romm: &RommMeta,
    dest_dir: &Path,
    ctx: &OpContext,
    zip_path: &Path,
) -> Result<Option<InstalledLayout>> {
    let staging_dir = staging_dir_for(romm, dest_dir);
    if !extract_downloaded_zip(zip_path, &staging_dir, ctx).await? {
        return Ok(None);
    }
    move_into_owned_dir(store, entry, romm, dest_dir, &staging_dir)
        .await
        .map(Some)
}

/// Extract `zip_path` into `staging_dir`, removing the ZIP once done or on
/// error. Returns `false` when cancelled.
async fn extract_downloaded_zip(
    zip_path: &Path,
    staging_dir: &Path,
    ctx: &OpContext,
) -> Result<bool> {
    let zip_for_extract = zip_path.to_path_buf();
    let staging_for_extract = staging_dir.to_path_buf();
    let ctx_for_extract = ctx.clone();
    let extracted = irori_core::task::spawn_blocking(move || {
        extract_zip_into_staging(&zip_for_extract, &staging_for_extract, &ctx_for_extract)
    })
    .await
    .context("extracting RomM archive stopped")?;

    match extracted {
        Ok(Outcome::Done) => {
            remove_file_best_effort(zip_path).await;
            Ok(true)
        }
        Ok(Outcome::Abort) => {
            cleanup_dir_best_effort(staging_dir).await;
            Ok(false)
        }
        Ok(Outcome::Error(msg)) => {
            cleanup_dir_best_effort(staging_dir).await;
            remove_file_best_effort(zip_path).await;
            bail!("{msg}");
        }
        Err(err) => {
            cleanup_dir_best_effort(staging_dir).await;
            remove_file_best_effort(zip_path).await;
            Err(err)
        }
    }
}

/// Move a finished `staging_dir` into `<dest_dir>/<game folder>/`, replacing
/// an older copy, and detect the file to launch inside it.
async fn move_into_owned_dir(
    store: &EmulationStore,
    entry: &RomEntry,
    romm: &RommMeta,
    dest_dir: &Path,
    staging_dir: &Path,
) -> Result<InstalledLayout> {
    let folder_seed = if !entry.stem.trim().is_empty() {
        entry.stem.as_str()
    } else if !romm.fs_name.trim().is_empty() {
        romm.fs_name.as_str()
    } else {
        entry.title.as_str()
    };
    let safe_folder = safe_component(folder_seed, &format!("romm-{}", romm.rom_id));
    let owned_dir = dest_dir.join(&safe_folder);

    if tokio::fs::try_exists(&owned_dir).await.unwrap_or(false) {
        let app = (store.settings)();
        let old = owned_dir.clone();
        irori_core::task::spawn_blocking(move || {
            fs_guard::ensure_deletable(&old, &app)?;
            irori_core_io::fs_guard::remove_dir_all(&old)
                .with_context(|| format!("replacing existing {}", old.display()))
        })
        .await
        .context("replacing existing ROM folder stopped")??;
    }

    if let Err(err) = tokio::fs::rename(staging_dir, &owned_dir).await {
        cleanup_dir_best_effort(staging_dir).await;
        return Err(err).with_context(|| format!("moving ROM folder to {}", owned_dir.display()));
    }

    let owned_for_scan = owned_dir.clone();
    let system_id = entry.system.clone();
    let folder_label = safe_folder.clone();
    let layout = irori_core::task::spawn_blocking(move || {
        detect_multi_file_layout(&owned_for_scan, &system_id, &folder_label)
    })
    .await
    .context("inspecting downloaded ROM folder stopped")??;

    Ok(layout)
}

async fn download_multi_files(
    client: &Client,
    rom: &Rom,
    fallback_total: u64,
    staging_dir: &Path,
    ctx: &OpContext,
) -> Result<bool> {
    let files = rom.files.as_slice();
    let mut planned: Vec<(&RomFile, PathBuf)> = Vec::with_capacity(files.len());
    for file in files {
        let rel = validate_rom_file_rel_path(rom, file)?;
        planned.push((file, rel));
    }

    let declared_total: u64 = files.iter().map(|f| f.file_size_bytes).sum();
    let total_bytes = if declared_total > 0 {
        Some(declared_total)
    } else if fallback_total > 0 {
        Some(fallback_total)
    } else {
        None
    };

    (ctx.step)("Downloading ROM files from RomM");
    let mut completed_before = 0u64;
    for (file, rel) in planned {
        if ctx.cancel.is_cancelled() {
            return Ok(false);
        }
        let staging_check = staging_dir.to_path_buf();
        let rel_check = rel.clone();
        irori_core::task::spawn_blocking(move || {
            archive_guard::ensure_no_symlinks(&staging_check, &rel_check)
        })
        .await
        .context("checking archive path stopped")??;

        let target = staging_dir.join(&rel);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let file_name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("file-{}", file.id));
        let part_path = target
            .parent()
            .unwrap_or(staging_dir)
            .join(format!(".{file_name}.part"));

        let api_path = file.content_api_path();
        let progress_cb = ctx.progress.clone();
        let cancel_token = ctx.cancel.clone();
        let base_done = completed_before;
        let dl = client
            .download_file(
                &api_path,
                &part_path,
                file.file_size_bytes,
                true,
                move |p: DownloadProgress| {
                    let done = base_done.saturating_add(p.downloaded_bytes);
                    emit_progress(&progress_cb, done, total_bytes);
                },
                move || cancel_token.is_cancelled(),
            )
            .await;

        let outcome = match dl {
            Ok(outcome) => outcome,
            Err(RommError::Cancelled) => return Ok(false),
            Err(err) => {
                return Err(map_authenticated_error(err))
                    .with_context(|| format!("Downloading {} from RomM", file.file_name));
            }
        };

        tokio::fs::rename(&part_path, &target)
            .await
            .with_context(|| format!("moving downloaded file to {}", target.display()))?;
        completed_before = completed_before.saturating_add(outcome.bytes_written);
    }

    Ok(true)
}

async fn cleanup_dir_best_effort(dir: &Path) {
    if let Err(err) = irori_core_io::fs_guard::remove_dir_all_async(dir).await
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cleaning temporary directory {}: {err}", dir.display());
    }
}

async fn remove_file_best_effort(path: &Path) {
    if let Err(err) = tokio::fs::remove_file(path).await
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("removing temporary file {}: {err}", path.display());
    }
}
