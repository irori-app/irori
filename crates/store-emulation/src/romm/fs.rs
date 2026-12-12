//! Archive extraction, multi-file layout detection, path validation, and
//! guarded local deletion for RomM downloads.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    AppSettings, InstallProgress, OpContext, Outcome, archive_guard, fs_guard, json_store,
};
use irori_engines::systems;
use irori_romm_api::RomFile;

use crate::{RomEntry, scan};

/// Maximum ZIP entries accepted when unpacking a multi-file RomM archive.
const MAX_ZIP_ENTRIES: usize = 100_000;

pub(crate) struct InstalledLayout {
    pub(crate) primary_path: PathBuf,
    pub(crate) discs: Vec<PathBuf>,
    pub(crate) total_size: u64,
    pub(crate) installed_files: Vec<PathBuf>,
    pub(crate) owned_dir: Option<PathBuf>,
}

pub(crate) fn validate_rom_file_rel_path(file: &RomFile) -> Result<PathBuf> {
    let raw_path = file.file_path.trim();
    let raw_name = file.file_name.trim();

    let rel = if !raw_path.is_empty() {
        let normalized = raw_path.replace('\\', "/");
        let parsed = archive_guard::relative_entry_path(Path::new(&normalized))
            .with_context(|| format!("unsafe path in RomM file list: {raw_path}"))?;
        if raw_path.ends_with('/') || raw_path.ends_with('\\') {
            if raw_name.is_empty() {
                bail!("unsafe empty file name in RomM file list");
            }
            let name_rel =
                archive_guard::relative_entry_path(Path::new(&raw_name.replace('\\', "/")))
                    .with_context(|| format!("unsafe file name in RomM file list: {raw_name}"))?;
            parsed.join(name_rel)
        } else {
            parsed
        }
    } else if !raw_name.is_empty() {
        let normalized = raw_name.replace('\\', "/");
        archive_guard::relative_entry_path(Path::new(&normalized))
            .with_context(|| format!("unsafe file name in RomM file list: {raw_name}"))?
    } else {
        bail!("RomM multi-file entry {} has an empty file name", file.id);
    };

    if !raw_name.is_empty() {
        let normalized_name = raw_name.replace('\\', "/");
        if archive_guard::relative_entry_path(Path::new(&normalized_name)).is_none() {
            bail!("unsafe file name in RomM file list: {raw_name}");
        }
    }
    Ok(rel)
}

pub(crate) fn extract_zip_into_staging(
    zip_path: &Path,
    staging: &Path,
    ctx: &OpContext,
) -> Result<Outcome> {
    if staging.exists() {
        std::fs::remove_dir_all(staging)
            .with_context(|| format!("cleaning staging {}", staging.display()))?;
    }
    std::fs::create_dir_all(staging)
        .with_context(|| format!("creating staging {}", staging.display()))?;

    (ctx.step)("Extracting ROM archive");
    let file = File::open(zip_path)
        .with_context(|| format!("opening downloaded archive {}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("{} is not a valid zip archive", zip_path.display()))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        bail!(
            "{} holds more than {} entries",
            zip_path.display(),
            MAX_ZIP_ENTRIES
        );
    }

    let mut total_bytes = 0u64;
    for i in 0..archive.len() {
        if let Ok(raw) = archive.by_index_raw(i) {
            total_bytes = total_bytes.saturating_add(raw.size());
        }
    }

    let mut done_bytes = 0u64;
    let mut buf = [0u8; 64 * 1024];
    for i in 0..archive.len() {
        if ctx.cancel.is_cancelled() {
            return Ok(Outcome::Abort);
        }
        let mut entry = archive.by_index(i)?;
        let entry_name = entry.name()?.into_owned();
        if entry.is_symlink() {
            bail!("unsafe symbolic link in RomM archive: {entry_name}");
        }
        let normalized = entry_name.replace('\\', "/");
        let Some(rel) = archive_guard::relative_entry_path(Path::new(&normalized)) else {
            bail!("unsafe path in RomM archive: {entry_name}");
        };
        archive_guard::ensure_no_symlinks(staging, &rel)?;
        let dest = staging.join(&rel);

        if entry.is_dir() {
            std::fs::create_dir_all(&dest)
                .with_context(|| format!("creating {}", dest.display()))?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let mut out =
            File::create(&dest).with_context(|| format!("creating {}", dest.display()))?;
        loop {
            if ctx.cancel.is_cancelled() {
                return Ok(Outcome::Abort);
            }
            let n = entry
                .read(&mut buf)
                .with_context(|| format!("reading {entry_name} from RomM archive"))?;
            if n == 0 {
                break;
            }
            let Some(chunk) = buf.get(..n) else { break };
            out.write_all(chunk)
                .with_context(|| format!("writing {}", dest.display()))?;
            done_bytes = done_bytes.saturating_add(n as u64);
        }
        emit_progress(
            &ctx.progress,
            done_bytes,
            (total_bytes > 0).then_some(total_bytes),
        );
    }

    Ok(Outcome::Done)
}

pub(crate) fn detect_multi_file_layout(
    owned_dir: &Path,
    system_id: &str,
    folder_label: &str,
) -> Result<InstalledLayout> {
    let system = systems::get(system_id);
    let mut primary_and_discs: Option<(PathBuf, Vec<PathBuf>)> = None;

    if let Some(sys) = system {
        if sys.id == "dos"
            && let Some(prog) = scan::dos_program(owned_dir)
        {
            primary_and_discs = Some((prog, Vec::new()));
        } else if !sys.folder_main.is_empty()
            && let Some(main) = sys
                .folder_main
                .iter()
                .map(|rel| owned_dir.join(rel))
                .find(|p| p.is_file())
        {
            primary_and_discs = Some((main, Vec::new()));
        } else if sys.id == "scummvm" {
            primary_and_discs = Some((owned_dir.to_path_buf(), Vec::new()));
        }
    }

    if primary_and_discs.is_none() {
        let mut overrides = HashMap::new();
        overrides.insert(owned_dir.to_path_buf(), system_id.to_string());
        let scanned = scan::scan(
            &[owned_dir.to_path_buf()],
            &overrides,
            &scan::ScanCache::default(),
            owned_dir,
            &|_| {},
        );
        if scanned.entries.len() == 1 {
            if let Some(first) = scanned.entries.into_iter().next() {
                primary_and_discs = Some((first.path, first.discs));
            }
        } else if scanned.entries.len() > 1 {
            let mut disc_paths: Vec<PathBuf> = scanned
                .entries
                .into_iter()
                .flat_map(|e| {
                    if e.discs.is_empty() {
                        vec![e.path]
                    } else {
                        e.discs
                    }
                })
                .collect();
            disc_paths.sort();
            disc_paths.dedup();
            let wants_playlist = system.is_some_and(|s| s.disc_images && s.multi_disc);
            let primary = if wants_playlist && disc_paths.len() > 1 {
                write_local_playlist(owned_dir, folder_label, &disc_paths)
                    .unwrap_or_else(|| disc_paths.first().cloned().unwrap_or_default())
            } else {
                disc_paths.first().cloned().unwrap_or_default()
            };
            primary_and_discs = Some((primary, disc_paths));
        }
    }

    let (installed_files, total_size) = collect_regular_files(owned_dir);
    let (primary_path, discs) = match primary_and_discs {
        Some((p, d)) if !p.as_os_str().is_empty() => (p, d),
        _ => {
            let fallback = pick_fallback_primary(&installed_files).with_context(|| {
                format!("No playable ROM files found in {}", owned_dir.display())
            })?;
            (fallback, Vec::new())
        }
    };

    Ok(InstalledLayout {
        primary_path,
        discs,
        total_size,
        installed_files,
        owned_dir: Some(owned_dir.to_path_buf()),
    })
}

fn write_local_playlist(dir: &Path, label: &str, discs: &[PathBuf]) -> Option<PathBuf> {
    let m3u_path = dir.join(format!("{}.m3u", safe_component(label, "playlist")));
    let mut text = String::new();
    for disc in discs {
        if let Ok(rel) = disc.strip_prefix(dir) {
            text.push_str(&rel.to_string_lossy());
        } else {
            text.push_str(&disc.to_string_lossy());
        }
        text.push('\n');
    }
    json_store::write_bytes(&m3u_path, text.as_bytes()).ok()?;
    Some(m3u_path)
}

fn collect_regular_files(root: &Path) -> (Vec<PathBuf>, u64) {
    let mut files = Vec::new();
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
        children.sort();
        for path in children {
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
                files.push(path);
            }
        }
    }
    files.sort();
    (files, total)
}

fn pick_fallback_primary(files: &[PathBuf]) -> Option<PathBuf> {
    const PREFERRED: &[&str] = &["m3u", "cue", "gdi", "chd", "iso", "rvz", "nsp", "xci"];
    for wanted in PREFERRED {
        if let Some(found) = files.iter().find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case(wanted))
        }) {
            return Some(found.clone());
        }
    }
    files.first().cloned()
}

/// Delete ONLY the local copy downloaded by Irori for `entry`.
///
/// For multi-file ROMs with a dedicated `owned_dir`, validates `owned_dir`
/// through [`fs_guard::ensure_deletable`] before removing it. For single-file
/// ROMs, removes only regular files recorded in `installed_files` while
/// verifying parent containment and never deleting the platform directory.
pub(crate) fn uninstall_local(entry: &RomEntry, app: &AppSettings) -> Result<()> {
    let romm = entry
        .romm
        .as_ref()
        .context("Entry is not managed by RomM")?;

    if let Some(owned_dir) = romm.owned_dir.as_deref() {
        if let Ok(meta) = std::fs::symlink_metadata(owned_dir) {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                bail!("Refusing to delete non-directory {}", owned_dir.display());
            }
            fs_guard::ensure_deletable(owned_dir, app)?;
            std::fs::remove_dir_all(owned_dir)
                .with_context(|| format!("removing {}", owned_dir.display()))?;
        }
        for file in &romm.installed_files {
            if file.starts_with(owned_dir) {
                continue;
            }
            delete_single_regular_file(file, &entry.root, app)?;
        }
        return Ok(());
    }

    for file in &romm.installed_files {
        delete_single_regular_file(file, &entry.root, app)?;
    }
    Ok(())
}

fn delete_single_regular_file(file: &Path, expected_root: &Path, app: &AppSettings) -> Result<()> {
    if !file.is_absolute() || file.components().any(|c| c == Component::ParentDir) {
        bail!("Refusing to delete unsafe path {}", file.display());
    }
    let meta = match std::fs::symlink_metadata(file) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err).with_context(|| format!("inspecting {}", file.display())),
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!("Refusing to delete non-regular file {}", file.display());
    }
    let parent = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .with_context(|| {
            format!(
                "Refusing to delete {} without a parent folder",
                file.display()
            )
        })?;
    let parent_canon =
        std::fs::canonicalize(parent).with_context(|| format!("resolving {}", parent.display()))?;
    let file_canon =
        std::fs::canonicalize(file).with_context(|| format!("resolving {}", file.display()))?;
    if !file_canon.starts_with(&parent_canon) || file_canon == parent_canon {
        bail!(
            "Refusing to delete {} outside its parent directory",
            file.display()
        );
    }
    if !expected_root.as_os_str().is_empty() && expected_root.exists() {
        let root_canon = std::fs::canonicalize(expected_root)
            .with_context(|| format!("resolving {}", expected_root.display()))?;
        if !parent_canon.starts_with(&root_canon) {
            bail!(
                "Refusing to delete {} outside its ROM download folder {}",
                file.display(),
                expected_root.display()
            );
        }
    }
    fs_guard::ensure_deletable(&file_canon, app)?;
    std::fs::remove_file(&file_canon)
        .with_context(|| format!("removing {}", file_canon.display()))?;
    Ok(())
}

pub(crate) fn safe_component(raw: &str, fallback: &str) -> String {
    let sanitized = irori_core::paths::sanitize(raw.trim());
    let trimmed = sanitized.trim_start_matches('.').trim();
    if trimmed.is_empty() || (trimmed == "_" && raw.trim().is_empty()) {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn emit_progress(sink: &irori_core::ProgressSink, done: u64, total: Option<u64>) {
    let percent = total
        .filter(|&t| t > 0)
        .map(|t| ((done as f64 / t as f64) * 100.0).min(100.0) as f32);
    sink(InstallProgress {
        percent,
        bytes_done: Some(done),
        bytes_total: total,
        ..Default::default()
    });
}
