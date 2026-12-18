//! Portable user-data isolation for managed emulator installations.
//!
//! Managed versions unpack into `<data>/engines/<id>/<version>/`. Without
//! isolation, a portable emulator writes saves, memory cards, shaders, and
//! settings directly inside the version folder, where upgrading or removing a
//! version can strand or destroy user data.
//!
//! [`PortableLayout`] keeps all persistent user data under
//! `<data>/engines/home/<id>/` across upgrades:
//! - [`PortableLayout::UserDirArg`] passes a user-directory CLI flag expanded
//!   with `{engine_home}` (for example Dolphin's `--user={engine_home}`).
//! - [`PortableLayout::MarkerAndLink`] writes a portable marker beside the
//!   executable (`portable.txt` / `portable.ini`) and links each configured
//!   user-data subdirectory into `<data>/engines/home/<id>/<subpath>` using
//!   NTFS directory junctions on Windows (`junction::create`, no developer
//!   mode required) or symlinks on Unix.
//!
//! [`migrate_legacy_portable`] idempotently moves real user-data folders from
//! older version directories into `<data>/engines/home/<id>/` without
//! overwriting newer files.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use crate::discovery::{Installation, Origin};
use crate::host::Os;
use crate::manifest::{EngineManifest, is_safe_relative_path};

/// How a managed emulator isolates its persistent user data in
/// `<data>/engines/home/<id>/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PortableLayout {
    /// Pass a CLI argument expanded with `{engine_home}` (e.g.
    /// `--user={engine_home}` for Dolphin).
    #[serde(rename_all = "camelCase")]
    UserDirArg { arg_template: String },
    /// Place `marker` beside the program and link each subdirectory in
    /// `link_dirs` to `<data>/engines/home/<id>/<subpath>`.
    #[serde(rename_all = "camelCase")]
    MarkerAndLink {
        marker: String,
        #[serde(default)]
        link_dirs: Vec<String>,
    },
}

impl PortableLayout {
    /// Validate paths and templates declared in a manifest.
    pub fn validate(&self, engine_id: &str) -> Result<()> {
        match self {
            PortableLayout::UserDirArg { arg_template } => {
                if arg_template.trim().is_empty() {
                    bail!("{engine_id}: portableLayout.argTemplate cannot be empty");
                }
            }
            PortableLayout::MarkerAndLink { marker, link_dirs } => {
                if !is_safe_relative_path(marker) {
                    bail!("{engine_id}: portableLayout.marker has unsafe path {marker:?}");
                }
                for dir in link_dirs {
                    if !is_safe_relative_path(dir) {
                        bail!("{engine_id}: portableLayout.linkDirs has unsafe path {dir:?}");
                    }
                }
            }
        }
        Ok(())
    }
}

/// Summary of a legacy portable data migration run.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub files_moved: usize,
    pub files_skipped_newer: usize,
}

/// Return the active [`PortableLayout`] for `manifest` on `os`, if any.
///
/// [`PortableLayout::UserDirArg`] applies on every OS where the engine is
/// managed. [`PortableLayout::MarkerAndLink`] applies on Windows, and on Unix
/// when either `portableMarker` declares that OS or `portableMarker` is
/// completely unset (explicit cross-platform configuration).
pub fn active_layout(manifest: &EngineManifest, os: Os) -> Option<&PortableLayout> {
    let layout = manifest.portable_layout.as_ref()?;
    match layout {
        PortableLayout::UserDirArg { .. } => Some(layout),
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

/// Prepare portable user-data isolation for `installation` before launch or
/// standalone open.
///
/// Returns extra CLI arguments to prepend (for [`PortableLayout::UserDirArg`]).
/// When `own_settings` is `true`, portable markers are removed and no user-dir
/// flag is injected so the emulator uses its native OS configuration path.
pub fn prepare(
    manifest: &EngineManifest,
    installation: &Installation,
    engine_dir: &Path,
    engine_home: &Path,
    own_settings: bool,
    os: Os,
) -> Result<Vec<OsString>> {
    if installation.origin != Origin::Managed {
        return Ok(Vec::new());
    }
    let Some(layout) = active_layout(manifest, os) else {
        sync_legacy_marker(manifest, engine_dir, own_settings, os)?;
        return Ok(Vec::new());
    };
    match layout {
        PortableLayout::UserDirArg { arg_template } => {
            // Remove any legacy portable marker beside the binary so the
            // engine honours `--user=` (or native OS settings when `own_settings`).
            let legacy_marker = engine_dir.join("portable.txt");
            if legacy_marker.is_file() {
                let _ = std::fs::remove_file(&legacy_marker);
            }
            if own_settings {
                return Ok(Vec::new());
            }
            std::fs::create_dir_all(engine_home)
                .with_context(|| format!("creating {}", engine_home.display()))?;
            let expanded =
                arg_template.replace("{engine_home}", &engine_home.display().to_string());
            Ok(vec![OsString::from(expanded)])
        }
        PortableLayout::MarkerAndLink { marker, link_dirs } => {
            let marker_path = engine_dir.join(marker);
            if own_settings {
                if marker_path.exists() {
                    let _ = std::fs::remove_file(&marker_path);
                }
                return Ok(Vec::new());
            }
            std::fs::create_dir_all(engine_home)
                .with_context(|| format!("creating {}", engine_home.display()))?;
            if !marker_path.exists() {
                std::fs::write(&marker_path, b"")
                    .with_context(|| format!("creating {}", marker_path.display()))?;
            }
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
            Ok(Vec::new())
        }
    }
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

/// Idempotently migrate real user-data folders from `previous_version_dirs`
/// into `engine_home` without overwriting newer files already in
/// `engine_home`.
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
        PortableLayout::UserDirArg { .. } => {
            // Legacy Windows portable installs (e.g. Dolphin with portable.txt)
            // stored user data inside `<version>/User/`.
            for ver_dir in previous_version_dirs {
                let legacy_user = ver_dir.join("User");
                if is_real_dir(&legacy_user) {
                    merge_dir_contents(&legacy_user, engine_home, &mut report)?;
                    remove_empty_dirs(&legacy_user);
                }
            }
        }
        PortableLayout::MarkerAndLink { link_dirs, .. } => {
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
            }
        }
    }
    Ok(report)
}

/// Whether `path` is a symlink (Unix) or directory junction (Windows).
fn is_dir_link(path: &Path) -> bool {
    #[cfg(windows)]
    {
        if junction::exists(path).unwrap_or(false) {
            return true;
        }
    }
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Whether `path` exists as a real directory (and not a symlink/junction).
fn is_real_dir(path: &Path) -> bool {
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
            irori_core::fs_guard::remove_dir_all(link_path)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn manifest_with_layout(layout: PortableLayout) -> EngineManifest {
        EngineManifest::parse(
            &serde_json::json!({
                "id": "test-emu",
                "name": "Test Emu",
                "license": "MIT",
                "systems": ["ps2"],
                "sources": [],
                "portableLayout": layout
            })
            .to_string(),
        )
        .unwrap()
    }

    fn managed_install(dir: &Path) -> Installation {
        Installation {
            engine: "test-emu".into(),
            origin: Origin::Managed,
            version: Some("1.0".into()),
            program: dir.join("emu"),
            flatpak: None,
            dir: Some(dir.to_path_buf()),
            size: 0,
        }
    }

    #[test]
    fn user_dir_arg_expands_engine_home_and_respects_own_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let engine_dir = tmp.path().join("engines/test-emu/1.0");
        let engine_home = tmp.path().join("engines/home/test-emu");
        std::fs::create_dir_all(&engine_dir).unwrap();
        std::fs::write(engine_dir.join("portable.txt"), b"").unwrap();

        let manifest = manifest_with_layout(PortableLayout::UserDirArg {
            arg_template: "-u={engine_home}".into(),
        });
        let inst = managed_install(&engine_dir);

        let args = prepare(
            &manifest,
            &inst,
            &engine_dir,
            &engine_home,
            false,
            Os::Linux,
        )
        .unwrap();
        assert_eq!(
            args,
            vec![OsString::from(format!("-u={}", engine_home.display()))]
        );
        assert!(engine_home.is_dir());
        assert!(!engine_dir.join("portable.txt").exists());

        let own = prepare(&manifest, &inst, &engine_dir, &engine_home, true, Os::Linux).unwrap();
        assert!(own.is_empty());
    }

    #[test]
    fn marker_and_link_creates_marker_and_links_preserving_home_on_version_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let engine_dir = tmp.path().join("engines/test-emu/1.0");
        let engine_home = tmp.path().join("engines/home/test-emu");
        std::fs::create_dir_all(engine_dir.join("memcards")).unwrap();
        std::fs::write(engine_dir.join("memcards/slot1.ps2"), b"save-data").unwrap();

        let manifest = manifest_with_layout(PortableLayout::MarkerAndLink {
            marker: "portable.ini".into(),
            link_dirs: vec!["memcards".into(), "inis".into()],
        });
        let inst = managed_install(&engine_dir);

        let args = prepare(
            &manifest,
            &inst,
            &engine_dir,
            &engine_home,
            false,
            Os::Linux,
        )
        .unwrap();
        assert!(args.is_empty());
        assert!(engine_dir.join("portable.ini").is_file());
        assert!(is_dir_link(&engine_dir.join("memcards")));
        assert!(is_dir_link(&engine_dir.join("inis")));
        assert_eq!(
            std::fs::read(engine_home.join("memcards/slot1.ps2")).unwrap(),
            b"save-data"
        );

        // Removing the version directory must not delete persistent engine_home data.
        irori_core::fs_guard::remove_dir_all(&engine_dir).unwrap();
        assert_eq!(
            std::fs::read(engine_home.join("memcards/slot1.ps2")).unwrap(),
            b"save-data"
        );
    }

    #[test]
    fn migrate_legacy_portable_preserves_newer_files_and_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let old_ver = tmp.path().join("engines/pcsx2/2.0");
        let engine_home = tmp.path().join("engines/home/pcsx2");
        std::fs::create_dir_all(old_ver.join("memcards")).unwrap();
        std::fs::create_dir_all(engine_home.join("memcards")).unwrap();

        // Older file in legacy version dir vs newer file already in engine_home.
        let legacy_keep = old_ver.join("memcards/only-legacy.ps2");
        let legacy_conflict = old_ver.join("memcards/shared.ps2");
        let home_conflict = engine_home.join("memcards/shared.ps2");
        std::fs::write(&legacy_keep, b"legacy-only").unwrap();
        std::fs::write(&legacy_conflict, b"older-save").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&home_conflict, b"newer-save").unwrap();

        let layout = PortableLayout::MarkerAndLink {
            marker: "portable.ini".into(),
            link_dirs: vec!["memcards".into()],
        };
        let first =
            migrate_legacy_portable(&layout, std::slice::from_ref(&old_ver), &engine_home).unwrap();
        assert_eq!(first.files_moved, 1);
        assert_eq!(first.files_skipped_newer, 1);
        assert_eq!(
            std::fs::read(engine_home.join("memcards/only-legacy.ps2")).unwrap(),
            b"legacy-only"
        );
        assert_eq!(
            std::fs::read(&home_conflict).unwrap(),
            b"newer-save",
            "newer file in engine_home must not be overwritten"
        );

        // Second run is idempotent: moves zero files.
        let second =
            migrate_legacy_portable(&layout, std::slice::from_ref(&old_ver), &engine_home).unwrap();
        assert_eq!(second.files_moved, 0);
    }

    #[test]
    fn migrate_legacy_user_dir_moves_dolphin_user_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let old_ver = tmp.path().join("engines/dolphin/2412");
        let engine_home = tmp.path().join("engines/home/dolphin");
        std::fs::create_dir_all(old_ver.join("User/GC")).unwrap();
        std::fs::write(old_ver.join("User/GC/MemoryCardA.USA.raw"), b"gc-save").unwrap();

        let layout = PortableLayout::UserDirArg {
            arg_template: "-u={engine_home}".into(),
        };
        let report = migrate_legacy_portable(&layout, &[old_ver], &engine_home).unwrap();
        assert_eq!(report.files_moved, 1);
        assert_eq!(
            std::fs::read(engine_home.join("GC/MemoryCardA.USA.raw")).unwrap(),
            b"gc-save"
        );
    }

    #[test]
    fn rejects_unsafe_portable_layout_paths() {
        let bad = PortableLayout::MarkerAndLink {
            marker: "../escape.txt".into(),
            link_dirs: vec!["memcards".into()],
        };
        assert!(bad.validate("test").is_err());

        let bad_dir = PortableLayout::MarkerAndLink {
            marker: "portable.txt".into(),
            link_dirs: vec!["/abs/path".into()],
        };
        assert!(bad_dir.validate("test").is_err());

        let empty_arg = PortableLayout::UserDirArg {
            arg_template: "  ".into(),
        };
        assert!(empty_arg.validate("test").is_err());
    }
}
