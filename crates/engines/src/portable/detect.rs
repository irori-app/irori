//! Auto-detection of existing portable emulator folders (single-emulator
//! folders and multi-emulator root folders such as `D:\Emulators`, Issue #708).
//!
//! All scans run strictly on demand — never on a background timer — and use
//! [`crate::discovery::locate_program`] plus [`super::inplace::ensure_safe_portable_root`]
//! so system directories are never adopted for in-place updates.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use irori_settings_schema::AppSettings;

use crate::discovery::locate_program;
use crate::host::Os;
use crate::manifest::EngineManifest;
use crate::portable::inplace::{detect_existing_protected, ensure_safe_portable_root};
use crate::portable::protected_paths;

/// One portable emulator recognized inside a user folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedPortable {
    pub engine_id: String,
    pub engine_name: String,
    pub dir: PathBuf,
    pub program: PathBuf,
    /// Protected folders/files already present inside `dir` (e.g. `bios`, `saves`).
    pub existing_protected: Vec<String>,
    /// Whether `dir` passes `fs_guard` for safe in-place updates (`ExternalPortable`).
    pub safe_for_inplace: bool,
}

/// Inspect a single folder `dir` and identify which known emulator lives there,
/// if any, by matching each manifest's declared host `binaries`.
pub fn detect_portable_in_dir(dir: &Path, app: &AppSettings) -> Option<DetectedPortable> {
    detect_portable_in_dir_for(dir, Os::current(), app)
}

pub(crate) fn detect_portable_in_dir_for(
    dir: &Path,
    os: Os,
    app: &AppSettings,
) -> Option<DetectedPortable> {
    if !dir.is_dir() {
        return None;
    }
    let dir_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let safe_for_inplace = ensure_safe_portable_root(dir, app).is_ok();

    let mut best: Option<(i32, DetectedPortable)> = None;
    for manifest in crate::engines().iter() {
        let names = manifest.binaries.get(os);
        if names.is_empty() {
            continue;
        }
        let Some(program) = locate_program(dir, names) else {
            continue;
        };
        let candidates = protected_paths(manifest, os, &[]);
        let existing_protected = detect_existing_protected(dir, &candidates);

        // Prefer exact folder name match, shallower executable path, and more
        // matching portable data folders.
        let mut score = 0i32;
        if dir_name.contains(&manifest.id.to_ascii_lowercase())
            || dir_name.contains(&manifest.name.to_ascii_lowercase())
        {
            score += 40;
        }
        if program.parent() == Some(dir) {
            score += 20;
        }
        score += (existing_protected.len() as i32).min(10) * 5;
        if !manifest.custom {
            score += 10;
        }

        let item = DetectedPortable {
            engine_id: manifest.id.clone(),
            engine_name: manifest.name.clone(),
            dir: dir.to_path_buf(),
            program,
            existing_protected,
            safe_for_inplace,
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, item));
        }
    }
    best.map(|(_, item)| item)
}

/// Given an executable chosen by the user (`Choose program…`) for `manifest`,
/// decide whether its containing directory should be auto-adopted as an
/// `ExternalPortable` folder (enabling safe in-place updates while preserving
/// BIOS/saves/configs).
///
/// Returns `Some(portable_dir)` only when:
/// 1. `portable_dir` passes `fs_guard::ensure_deletable` (so `%ProgramFiles%`,
///    `$HOME`, `/usr`, etc. are never adopted), AND
/// 2. the folder actually looks portable (has at least one existing protected
///    folder/file from `protected_paths`, a `portable.txt`/`portable.ini`
///    marker, or a `cores/` / `system/` folder for RetroArch).
pub fn detect_portable_for_program(
    manifest: &EngineManifest,
    program: &Path,
    app: &AppSettings,
) -> Option<PathBuf> {
    detect_portable_for_program_for(manifest, program, Os::current(), app)
}

pub(crate) fn detect_portable_for_program_for(
    manifest: &EngineManifest,
    program: &Path,
    os: Os,
    app: &AppSettings,
) -> Option<PathBuf> {
    // Both regular executables and macOS `.app` bundles sit inside their parent portable folder.
    let dir = program.parent()?;
    if ensure_safe_portable_root(dir, app).is_err() {
        return None;
    }
    let candidates = protected_paths(manifest, os, &[]);
    let found = detect_existing_protected(dir, &candidates);
    let has_retroarch_dirs = manifest.kind == crate::EngineKind::Retroarch
        && (dir.join("cores").is_dir() || dir.join("system").is_dir());
    let has_marker = dir.join("portable.txt").is_file() || dir.join("portable.ini").is_file();
    if !found.is_empty() || has_retroarch_dirs || has_marker {
        Some(dir.to_path_buf())
    } else {
        None
    }
}

/// Scan a user-chosen root folder (for example `D:\Emulators`, Issue #708) on
/// demand: checks direct subdirectories (and the root itself if it holds a
/// single emulator) and returns every recognized portable emulator, sorted by
/// display name and deduplicated by `engine_id`.
pub fn scan_emulators_root(root: &Path, app: &AppSettings) -> Vec<DetectedPortable> {
    scan_emulators_root_for(root, Os::current(), app)
}

pub(crate) fn scan_emulators_root_for(
    root: &Path,
    os: Os,
    app: &AppSettings,
) -> Vec<DetectedPortable> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();

    if let Ok(entries) = std::fs::read_dir(root) {
        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        irori_core::util::sort_by_key(&mut subdirs, |p| {
            p.file_name().map(std::ffi::OsStr::to_os_string)
        });
        for sub in subdirs {
            if let Some(det) = detect_portable_in_dir_for(&sub, os, app)
                && seen.insert(det.engine_id.clone())
            {
                found.push(det);
            }
        }
    }

    // If the user pointed straight at a single emulator folder (not a parent
    // container), detect it directly too.
    if found.is_empty()
        && let Some(det) = detect_portable_in_dir_for(root, os, app)
    {
        found.push(det);
    }

    irori_core::util::sort_by_key(&mut found, |d| d.engine_name.to_lowercase());
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_empty(path: &Path) {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(path, b"bin").unwrap();
    }

    #[test]
    fn detects_single_and_multi_emulator_portable_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Emulators");
        let app = AppSettings::default();

        // Populate PCSX2 and Dolphin portable subfolders for Windows.
        let pcsx2_dir = root.join("PCSX2");
        write_empty(&pcsx2_dir.join("pcsx2-qt.exe"));
        write_empty(&pcsx2_dir.join("portable.txt"));
        std::fs::create_dir_all(pcsx2_dir.join("bios")).unwrap();
        std::fs::create_dir_all(pcsx2_dir.join("memcards")).unwrap();

        let dolphin_dir = root.join("Dolphin");
        write_empty(&dolphin_dir.join("Dolphin.exe"));
        write_empty(&dolphin_dir.join("portable.txt"));
        std::fs::create_dir_all(dolphin_dir.join("User")).unwrap();

        let single = detect_portable_in_dir_for(&pcsx2_dir, Os::Windows, &app)
            .expect("detects PCSX2 in single folder");
        assert_eq!(single.engine_id, "pcsx2");
        assert!(single.safe_for_inplace);
        assert!(
            single
                .existing_protected
                .iter()
                .any(|p| p.eq_ignore_ascii_case("bios"))
        );

        let multi = scan_emulators_root_for(&root, Os::Windows, &app);
        let ids: Vec<&str> = multi.iter().map(|d| d.engine_id.as_str()).collect();
        assert_eq!(ids, ["dolphin", "pcsx2"]);
    }

    #[test]
    fn detect_portable_for_program_requires_portable_evidence() {
        let tmp = tempfile::tempdir().unwrap();
        let app = AppSettings::default();
        let pcsx2 = crate::engine("pcsx2").unwrap();

        let bare = tmp.path().join("bare");
        let exe = bare.join("pcsx2-qt.exe");
        write_empty(&exe);
        assert!(
            detect_portable_for_program_for(&pcsx2, &exe, Os::Windows, &app).is_none(),
            "bare folder without portable markers/saves stays Origin::Custom"
        );

        std::fs::create_dir_all(bare.join("memcards")).unwrap();
        let adopted = detect_portable_for_program_for(&pcsx2, &exe, Os::Windows, &app)
            .expect("folder with memcards promotes to ExternalPortable");
        assert_eq!(adopted, bare);
    }
}
