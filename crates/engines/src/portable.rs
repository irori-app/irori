//! Portable user-data isolation for managed emulator installations and safe
//! in-place updating for adopted external portable emulator folders.
//!
//! Managed versions unpack into `<data>/engines/<id>/<version>/`. Without
//! isolation, a portable emulator writes saves, memory cards, BIOS, shaders,
//! and settings directly inside the version folder, where upgrading or
//! removing a version can strand or destroy user data.
//!
//! [`PortableLayout`] keeps all persistent user data under
//! `<data>/engines/home/<id>/` across upgrades:
//! - [`PortableLayout::UserDirArg`] passes a user-directory CLI flag expanded
//!   with `{engine_home}` (for example Dolphin's `--user={engine_home}`).
//! - [`PortableLayout::MarkerAndLink`] writes a portable marker beside the
//!   executable (`portable.txt` / `portable.ini`), links `link_dirs` into
//!   `<data>/engines/home/<id>/<subpath>` via NTFS junctions or Unix symlinks,
//!   and hardlinks/syncs `preserve_files` into `engine_home`.
//! - [`PortableLayout::InPlaceData`] links `link_dirs` and hardlinks/syncs
//!   `preserve_files` without writing a marker file (for emulators like RPCS3,
//!   Cemu, PPSSPP, Azahar, Vita3K, shadPS4, melonDS, and ares).
//! - [`PortableLayout::EnvDirs`] sets environment variables expanded with
//!   `{engine_home}` when starting the emulator.
//!
//! [`inplace`] provides atomic, rollback-capable in-place updates for
//! user-adopted external portable folders that preserve BIOS, saves, configs,
//! and protected directories untouched.

pub mod detect;
pub mod inplace;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use crate::discovery::{Installation, Origin};
use crate::host::Os;
use crate::manifest::{EngineManifest, is_safe_relative_path};

/// Universal user-data folder/file names always protected during in-place
/// updates of external portable folders so saves, BIOS, and configs can never
/// be clobbered even when a manifest omits them.
pub(crate) const UNIVERSAL_PROTECTED: &[&str] = &[
    "bios",
    "BIOS",
    "saves",
    "Saves",
    "save",
    "memcards",
    "sstates",
    "states",
    "cheats",
    "config",
    "configs",
    "inis",
    "user",
    "User",
    "mlc01",
    "dev_hdd0",
    "dev_flash",
    "memstick",
    "content",
    "nand",
    "sdmc",
    "sysdata",
    "Firmware",
    "portable.txt",
    "portable.ini",
];

/// How a managed emulator isolates its persistent user data in
/// `<data>/engines/home/<id>/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PortableLayout {
    /// Pass a CLI argument expanded with `{engine_home}` (e.g.
    /// `--user={engine_home}` for Dolphin).
    #[serde(rename_all = "camelCase")]
    UserDirArg {
        arg_template: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        legacy_dirs: Vec<String>,
    },
    /// Place `marker` beside the program, link each subdirectory in `link_dirs`
    /// to `<data>/engines/home/<id>/<subpath>`, and persist root-level
    /// `preserve_files` in `<data>/engines/home/<id>/`.
    #[serde(rename_all = "camelCase")]
    MarkerAndLink {
        marker: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        link_dirs: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        preserve_files: Vec<String>,
    },
    /// Link `link_dirs` and persist `preserve_files` into
    /// `<data>/engines/home/<id>/` without creating a portable marker file.
    /// When `hosts` is empty, applies on Windows (where unzipped emulators
    /// keep user data beside the `.exe`); set `hosts` explicitly to also apply
    /// on Linux/macOS.
    #[serde(rename_all = "camelCase")]
    InPlaceData {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        link_dirs: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        preserve_files: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        hosts: Vec<Os>,
    },
    /// Redirect persistent user data via environment variables expanded with
    /// `{engine_home}`.
    #[serde(rename_all = "camelCase")]
    EnvDirs { env: BTreeMap<String, String> },
}

impl PortableLayout {
    /// Validate paths and templates declared in a manifest.
    pub fn validate(&self, engine_id: &str) -> Result<()> {
        match self {
            PortableLayout::UserDirArg {
                arg_template,
                legacy_dirs,
            } => {
                if arg_template.trim().is_empty() {
                    bail!("{engine_id}: portableLayout.argTemplate cannot be empty");
                }
                for dir in legacy_dirs {
                    if !is_safe_relative_path(dir) {
                        bail!("{engine_id}: portableLayout.legacyDirs has unsafe path {dir:?}");
                    }
                }
            }
            PortableLayout::MarkerAndLink {
                marker,
                link_dirs,
                preserve_files,
            } => {
                if !is_safe_relative_path(marker) {
                    bail!("{engine_id}: portableLayout.marker has unsafe path {marker:?}");
                }
                validate_rel_list(engine_id, "linkDirs", link_dirs)?;
                validate_rel_list(engine_id, "preserveFiles", preserve_files)?;
            }
            PortableLayout::InPlaceData {
                link_dirs,
                preserve_files,
                ..
            } => {
                validate_rel_list(engine_id, "linkDirs", link_dirs)?;
                validate_rel_list(engine_id, "preserveFiles", preserve_files)?;
            }
            PortableLayout::EnvDirs { env } => {
                if env.is_empty() {
                    bail!("{engine_id}: portableLayout.env cannot be empty");
                }
                for key in env.keys() {
                    if key.trim().is_empty() || key.contains('=') {
                        bail!("{engine_id}: portableLayout.env has invalid key {key:?}");
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether `file` is persisted inside `<data>/engines/home/<id>/` by this
    /// layout.
    pub fn preserves_file(&self, file: &str) -> bool {
        match self {
            PortableLayout::UserDirArg { .. } | PortableLayout::EnvDirs { .. } => true,
            PortableLayout::MarkerAndLink { preserve_files, .. }
            | PortableLayout::InPlaceData { preserve_files, .. } => {
                preserve_files.iter().any(|f| f.eq_ignore_ascii_case(file))
            }
        }
    }
}

fn validate_rel_list(engine_id: &str, field: &str, list: &[String]) -> Result<()> {
    for item in list {
        if !is_safe_relative_path(item) {
            bail!("{engine_id}: portableLayout.{field} has unsafe path {item:?}");
        }
    }
    Ok(())
}

/// Extra launch arguments and environment variables returned by [`prepare`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PreparedPortable {
    pub args: Vec<OsString>,
    pub env: BTreeMap<String, String>,
}

/// Summary of a legacy portable data migration run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub files_moved: usize,
    pub files_skipped_newer: usize,
}

/// Return the active [`PortableLayout`] for `manifest` on `os`, if any.
///
/// [`PortableLayout::UserDirArg`], [`PortableLayout::InPlaceData`], and
/// [`PortableLayout::EnvDirs`] apply on every OS where the engine is managed.
/// [`PortableLayout::MarkerAndLink`] applies on Windows, and on Unix when
/// either `portableMarker` declares that OS or `portableMarker` is completely
/// unset (explicit cross-platform configuration).
pub fn active_layout(manifest: &EngineManifest, os: Os) -> Option<&PortableLayout> {
    let layout = manifest.portable_layout.as_ref()?;
    match layout {
        PortableLayout::UserDirArg { .. } | PortableLayout::EnvDirs { .. } => Some(layout),
        PortableLayout::InPlaceData { hosts, .. } => {
            if hosts.is_empty() {
                (os == Os::Windows).then_some(layout)
            } else {
                hosts.contains(&os).then_some(layout)
            }
        }
        PortableLayout::MarkerAndLink { .. } => {
            let has_any_marker = manifest.portable_marker.linux.is_some()
                || manifest.portable_marker.macos.is_some()
                || manifest.portable_marker.windows.is_some();
            if os == Os::Windows || manifest.portable_marker.get(os).is_some() || !has_any_marker {
                Some(layout)
            } else {
                None
            }
        }
    }
}

/// Collect all relative paths (folders and files) that must be preserved when
/// updating an adopted external portable folder for `manifest` on `os`.
pub fn protected_paths(manifest: &EngineManifest, os: Os, extra: &[String]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for p in UNIVERSAL_PROTECTED {
        set.insert((*p).to_string());
    }
    if let Some(layout) = &manifest.portable_layout {
        match layout {
            PortableLayout::UserDirArg { legacy_dirs, .. } => {
                set.insert("User".to_string());
                for d in legacy_dirs {
                    if is_safe_relative_path(d) {
                        set.insert(d.clone());
                    }
                }
            }
            PortableLayout::MarkerAndLink {
                marker,
                link_dirs,
                preserve_files,
            } => {
                if is_safe_relative_path(marker) {
                    set.insert(marker.clone());
                }
                for p in link_dirs.iter().chain(preserve_files.iter()) {
                    if is_safe_relative_path(p) {
                        set.insert(p.clone());
                    }
                }
            }
            PortableLayout::InPlaceData {
                link_dirs,
                preserve_files,
                ..
            } => {
                for p in link_dirs.iter().chain(preserve_files.iter()) {
                    if is_safe_relative_path(p) {
                        set.insert(p.clone());
                    }
                }
            }
            PortableLayout::EnvDirs { .. } => {}
        }
    }
    if let Some(marker) = manifest.portable_marker.get(os)
        && is_safe_relative_path(marker)
    {
        set.insert(marker.clone());
    }
    if let Some(bios) = manifest.bios_dir.get(os)
        && let Some(rel) = bios
            .strip_prefix("{engine_dir}/")
            .or_else(|| bios.strip_prefix("{engine_dir}\\"))
    {
        let normalized = rel.replace('\\', "/");
        if is_safe_relative_path(&normalized) {
            set.insert(normalized);
        }
    }
    for p in manifest.preserve_paths.iter().chain(extra.iter()) {
        if is_safe_relative_path(p) {
            set.insert(p.clone());
        }
    }
    set.into_iter().collect()
}

/// Prepare portable user-data isolation for `installation` before launch or
/// standalone open.
///
/// Returns extra CLI arguments and environment variables to attach. When
/// `own_settings` is `true`, portable markers are removed and no user-dir flag
/// or env override is injected so the emulator uses its native OS paths.
pub fn prepare(
    manifest: &EngineManifest,
    installation: &Installation,
    engine_dir: &Path,
    engine_home: &Path,
    own_settings: bool,
    os: Os,
) -> Result<PreparedPortable> {
    if installation.origin != Origin::Managed {
        return Ok(PreparedPortable::default());
    }
    let Some(layout) = active_layout(manifest, os) else {
        sync_legacy_marker(manifest, engine_dir, own_settings, os)?;
        return Ok(PreparedPortable::default());
    };
    match layout {
        PortableLayout::UserDirArg { arg_template, .. } => {
            let legacy_marker = engine_dir.join("portable.txt");
            if legacy_marker.is_file() {
                let _ = std::fs::remove_file(&legacy_marker);
            }
            if own_settings {
                return Ok(PreparedPortable::default());
            }
            std::fs::create_dir_all(engine_home)
                .with_context(|| format!("creating {}", engine_home.display()))?;
            let expanded =
                arg_template.replace("{engine_home}", &engine_home.display().to_string());
            Ok(PreparedPortable {
                args: vec![OsString::from(expanded)],
                env: BTreeMap::new(),
            })
        }
        PortableLayout::MarkerAndLink {
            marker,
            link_dirs,
            preserve_files,
        } => {
            let marker_path = engine_dir.join(marker);
            if own_settings {
                if marker_path.exists() {
                    let _ = std::fs::remove_file(&marker_path);
                }
                return Ok(PreparedPortable::default());
            }
            std::fs::create_dir_all(engine_home)
                .with_context(|| format!("creating {}", engine_home.display()))?;
            if !marker_path.exists() {
                std::fs::write(&marker_path, b"")
                    .with_context(|| format!("creating {}", marker_path.display()))?;
            }
            prepare_links_and_files(engine_dir, engine_home, link_dirs, preserve_files)?;
            Ok(PreparedPortable::default())
        }
        PortableLayout::InPlaceData {
            link_dirs,
            preserve_files,
            ..
        } => {
            if own_settings {
                return Ok(PreparedPortable::default());
            }
            std::fs::create_dir_all(engine_home)
                .with_context(|| format!("creating {}", engine_home.display()))?;
            prepare_links_and_files(engine_dir, engine_home, link_dirs, preserve_files)?;
            Ok(PreparedPortable::default())
        }
        PortableLayout::EnvDirs { env } => {
            if own_settings {
                return Ok(PreparedPortable::default());
            }
            std::fs::create_dir_all(engine_home)
                .with_context(|| format!("creating {}", engine_home.display()))?;
            let home_str = engine_home.display().to_string();
            let expanded = env
                .iter()
                .map(|(k, v)| (k.clone(), v.replace("{engine_home}", &home_str)))
                .collect();
            Ok(PreparedPortable {
                args: Vec::new(),
                env: expanded,
            })
        }
    }
}

fn prepare_links_and_files(
    engine_dir: &Path,
    engine_home: &Path,
    link_dirs: &[String],
    preserve_files: &[String],
) -> Result<()> {
    for sub in link_dirs {
        if !is_safe_relative_path(sub) {
            continue;
        }
        let target = engine_home.join(sub);
        std::fs::create_dir_all(&target)
            .with_context(|| format!("creating {}", target.display()))?;
        let link_path = engine_dir.join(sub);
        ensure_dir_link(&link_path, &target)?;
    }
    for rel in preserve_files {
        if !is_safe_relative_path(rel) {
            continue;
        }
        ensure_preserved_file(&engine_dir.join(rel), &engine_home.join(rel))?;
    }
    Ok(())
}

/// Sync any preserved root-level files modified inside `engine_dir` (for
/// example by an emulator saving via atomic rename, which breaks hard links)
/// back into `engine_home` without overwriting newer files in `engine_home`.
pub fn sync_preserved_files_back(
    manifest: &EngineManifest,
    engine_dir: &Path,
    engine_home: &Path,
    os: Os,
) -> Result<MigrationReport> {
    let mut report = MigrationReport::default();
    let Some(layout) = active_layout(manifest, os) else {
        return Ok(report);
    };
    let preserve_files = match layout {
        PortableLayout::MarkerAndLink { preserve_files, .. }
        | PortableLayout::InPlaceData { preserve_files, .. } => preserve_files,
        _ => return Ok(report),
    };
    if preserve_files.is_empty() {
        return Ok(report);
    }
    std::fs::create_dir_all(engine_home)
        .with_context(|| format!("creating {}", engine_home.display()))?;
    for rel in preserve_files {
        if !is_safe_relative_path(rel) {
            continue;
        }
        let src = engine_dir.join(rel);
        let dst = engine_home.join(rel);
        if is_regular_file(&src) {
            copy_if_newer(&src, &dst, &mut report)?;
        }
    }
    Ok(report)
}

fn ensure_preserved_file(dir_file: &Path, home_file: &Path) -> Result<()> {
    let dir_exists = is_regular_file(dir_file);
    let home_exists = is_regular_file(home_file);
    match (dir_exists, home_exists) {
        (true, false) => {
            if let Some(parent) = home_file.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            if std::fs::rename(dir_file, home_file).is_err() {
                std::fs::copy(dir_file, home_file)
                    .with_context(|| format!("copying {}", dir_file.display()))?;
                if let Err(e) = std::fs::remove_file(dir_file) {
                    tracing::debug!("removing migrated {}: {e}", dir_file.display());
                }
            }
            link_or_copy_file(home_file, dir_file)?;
        }
        (false, true) => {
            link_or_copy_file(home_file, dir_file)?;
        }
        (true, true) => {
            // If the emulator rewrote `dir_file` via atomic rename, sync newer
            // contents back to `home_file` and re-link.
            let dir_m = modified_time(dir_file);
            let home_m = modified_time(home_file);
            if matches!((dir_m, home_m), (Some(d), Some(h)) if d > h) {
                std::fs::copy(dir_file, home_file)
                    .with_context(|| format!("syncing {}", dir_file.display()))?;
                if let Err(e) = std::fs::remove_file(dir_file) {
                    tracing::debug!("removing synced {}: {e}", dir_file.display());
                }
                link_or_copy_file(home_file, dir_file)?;
            } else if matches!((dir_m, home_m), (Some(d), Some(h)) if h > d) {
                if let Err(e) = std::fs::remove_file(dir_file) {
                    tracing::debug!("removing older {}: {e}", dir_file.display());
                }
                link_or_copy_file(home_file, dir_file)?;
            }
        }
        (false, false) => {}
    }
    Ok(())
}

fn link_or_copy_file(src_home: &Path, dst_dir: &Path) -> Result<()> {
    if let Some(parent) = dst_dir.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    if std::fs::hard_link(src_home, dst_dir).is_err() {
        std::fs::copy(src_home, dst_dir)
            .with_context(|| format!("copying {} to {}", src_home.display(), dst_dir.display()))?;
    }
    Ok(())
}

fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

fn sync_legacy_marker(
    manifest: &EngineManifest,
    engine_dir: &Path,
    own_settings: bool,
    os: Os,
) -> Result<()> {
    if let Some(marker) = manifest.portable_marker.get(os) {
        let marker_path = engine_dir.join(marker);
        if !own_settings && !marker_path.exists() {
            std::fs::write(&marker_path, b"")
                .with_context(|| format!("creating {}", marker_path.display()))?;
        } else if own_settings && marker_path.exists() {
            let _ = std::fs::remove_file(&marker_path);
        }
    }
    Ok(())
}

/// Idempotently migrate real user-data folders and preserved files from
/// `previous_version_dirs` into `engine_home` without overwriting newer files
/// already in `engine_home`.
///
/// Existing symlinks and junctions are skipped so repeated runs are no-ops.
pub fn migrate_legacy_portable(
    layout: &PortableLayout,
    previous_version_dirs: &[PathBuf],
    engine_home: &Path,
) -> Result<MigrationReport> {
    let mut report = MigrationReport::default();
    if previous_version_dirs.is_empty() {
        return Ok(report);
    }
    std::fs::create_dir_all(engine_home)
        .with_context(|| format!("creating {}", engine_home.display()))?;

    match layout {
        PortableLayout::UserDirArg { legacy_dirs, .. } => {
            for ver_dir in previous_version_dirs {
                let mut candidates = vec!["User".to_string()];
                candidates.extend(legacy_dirs.iter().cloned());
                for rel in candidates {
                    if !is_safe_relative_path(&rel) {
                        continue;
                    }
                    let legacy = ver_dir.join(&rel);
                    if is_real_dir(&legacy) {
                        merge_dir_contents(&legacy, engine_home, &mut report)?;
                        remove_empty_dirs(&legacy);
                    }
                }
            }
        }
        PortableLayout::MarkerAndLink {
            link_dirs,
            preserve_files,
            ..
        }
        | PortableLayout::InPlaceData {
            link_dirs,
            preserve_files,
            ..
        } => {
            for ver_dir in previous_version_dirs {
                for sub in link_dirs {
                    if !is_safe_relative_path(sub) {
                        continue;
                    }
                    let src = ver_dir.join(sub);
                    if is_real_dir(&src) {
                        let dst = engine_home.join(sub);
                        std::fs::create_dir_all(&dst)
                            .with_context(|| format!("creating {}", dst.display()))?;
                        merge_dir_contents(&src, &dst, &mut report)?;
                        remove_empty_dirs(&src);
                    }
                }
                for rel in preserve_files {
                    if !is_safe_relative_path(rel) {
                        continue;
                    }
                    let src = ver_dir.join(rel);
                    if is_regular_file(&src) {
                        let dst = engine_home.join(rel);
                        move_if_newer(&src, &dst, &mut report)?;
                    }
                }
            }
        }
        PortableLayout::EnvDirs { .. } => {}
    }
    Ok(report)
}

/// Whether `path` is a symlink (Unix) or directory junction (Windows).
pub(crate) fn is_dir_link(path: &Path) -> bool {
    #[cfg(windows)]
    {
        if junction::exists(path).unwrap_or(false) {
            return true;
        }
    }
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Whether `path` exists as a real directory (and not a symlink/junction).
pub(crate) fn is_real_dir(path: &Path) -> bool {
    !is_dir_link(path) && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Ensure `link_path` is a junction (Windows) or symlink (Unix) pointing to
/// `target`. If `link_path` is currently a real directory, its contents are
/// merged into `target` without overwriting newer files before replacing it
/// with the link.
fn ensure_dir_link(link_path: &Path, target: &Path) -> Result<()> {
    if is_dir_link(link_path) {
        if link_matches_target(link_path, target) {
            return Ok(());
        }
        remove_dir_link(link_path)
            .with_context(|| format!("removing stale link {}", link_path.display()))?;
    } else if std::fs::symlink_metadata(link_path).is_ok() {
        if link_path.is_dir() {
            let mut report = MigrationReport::default();
            merge_dir_contents(link_path, target, &mut report)?;
            irori_core_io::fs_guard::remove_dir_all(link_path)
                .with_context(|| format!("replacing {} with link", link_path.display()))?;
        } else {
            bail!(
                "cannot link {}: a regular file already exists there",
                link_path.display()
            );
        }
    }
    if let Some(parent) = link_path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    create_dir_link(target, link_path)
        .with_context(|| format!("linking {} -> {}", link_path.display(), target.display()))
}

fn link_matches_target(link_path: &Path, target: &Path) -> bool {
    #[cfg(windows)]
    {
        if let Ok(existing) = junction::get_target(link_path) {
            return existing == target;
        }
    }
    std::fs::read_link(link_path).is_ok_and(|existing| existing == target)
}

fn remove_dir_link(link_path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if junction::exists(link_path).unwrap_or(false) {
            junction::delete(link_path)?;
            return std::fs::remove_dir(link_path);
        }
    }
    std::fs::remove_file(link_path).or_else(|_| std::fs::remove_dir(link_path))
}

#[cfg(windows)]
fn create_dir_link(target: &Path, link_path: &Path) -> std::io::Result<()> {
    junction::create(target, link_path)
}

#[cfg(unix)]
fn create_dir_link(target: &Path, link_path: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link_path)
}

fn merge_dir_contents(src: &Path, dst: &Path, report: &mut MigrationReport) -> Result<()> {
    let entries = match std::fs::read_dir(src) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", src.display())),
    };
    for entry in entries {
        let entry = entry?;
        let src_path = entry.path();
        let meta = std::fs::symlink_metadata(&src_path)?;
        // Never follow symlinks during legacy migration to prevent traversal.
        if meta.file_type().is_symlink() {
            continue;
        }
        let dst_path = dst.join(entry.file_name());
        if meta.is_dir() {
            if is_dir_link(&src_path) {
                continue;
            }
            std::fs::create_dir_all(&dst_path)
                .with_context(|| format!("creating {}", dst_path.display()))?;
            merge_dir_contents(&src_path, &dst_path, report)?;
        } else if meta.is_file() {
            move_if_newer(&src_path, &dst_path, report)?;
        }
    }
    Ok(())
}

fn copy_if_newer(src: &Path, dst: &Path, report: &mut MigrationReport) -> Result<()> {
    if dst.exists() {
        let src_mtime = modified_time(src);
        let dst_mtime = modified_time(dst);
        let src_is_strictly_newer = matches!((src_mtime, dst_mtime), (Some(s), Some(d)) if s > d);
        if !src_is_strictly_newer {
            report.files_skipped_newer += 1;
            return Ok(());
        }
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::copy(src, dst)
        .with_context(|| format!("copying {} to {}", src.display(), dst.display()))?;
    report.files_moved += 1;
    Ok(())
}

fn move_if_newer(src: &Path, dst: &Path, report: &mut MigrationReport) -> Result<()> {
    if dst.exists() {
        let src_mtime = modified_time(src);
        let dst_mtime = modified_time(dst);
        let src_is_strictly_newer = matches!((src_mtime, dst_mtime), (Some(s), Some(d)) if s > d);
        if !src_is_strictly_newer {
            report.files_skipped_newer += 1;
            return Ok(());
        }
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    if std::fs::rename(src, dst).is_err() {
        std::fs::copy(src, dst)
            .with_context(|| format!("copying {} to {}", src.display(), dst.display()))?;
        std::fs::remove_file(src)
            .with_context(|| format!("removing migrated {}", src.display()))?;
    }
    report.files_moved += 1;
    Ok(())
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn remove_empty_dirs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if is_real_dir(&path) {
            remove_empty_dirs(&path);
        }
    }
    let _ = std::fs::remove_dir(dir);
}
