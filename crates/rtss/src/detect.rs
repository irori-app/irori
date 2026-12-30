//! External, user-managed Windows RTSS installation detection.
//!
//! Irori never downloads, extracts, installs, updates, or modifies an RTSS
//! installation. Detection reads the standard Windows registry keys
//! (`HKLM\SOFTWARE\WOW6432Node\Unwinder\RTSS` and
//! `HKLM\SOFTWARE\Unwinder\RTSS` checking both `InstallDir` and
//! `InstallPath`) and falls back to `Program Files (x86)` / `Program Files`,
//! while strictly rejecting any path located inside Irori's own data directory
//! (`Paths::get().data_dir()`).

use std::path::{Component, Path, PathBuf};

use anyhow::{Result, bail};
use irori_core::Paths;
use irori_core_io::json_store;
use irori_settings_schema::hud::RtssLocalState;

/// Read machine-local external RTSS state (`<data>/state/rtss-install.json`).
pub fn load_local_state() -> RtssLocalState {
    json_store::read_or_default(&Paths::get().rtss_install_state_file())
}

/// Persist machine-local external RTSS state.
pub fn save_local_state(state: &RtssLocalState) -> Result<()> {
    json_store::write(&Paths::get().rtss_install_state_file(), state)
}

/// Executable path inside a given RTSS directory.
pub fn rtss_exe_in(dir: &Path) -> PathBuf {
    dir.join("RTSS.exe")
}

/// Check whether `dir` contains a valid RTSS installation (`RTSS.exe`).
pub fn is_valid_rtss_dir(dir: &Path) -> bool {
    rtss_exe_in(dir).is_file()
}

/// Normalize path components lexically (resolving `.` and `..`) without
/// requiring the path to exist on disk.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve a path to a canonical form even when it contains non-existent
/// segments (such as `nonexistent/../real` or a not-yet-created child under a
/// symlinked ancestor like macOS `/var` -> `/private/var`).
fn normalize_resolving_ancestors(path: &Path) -> PathBuf {
    if let Ok(canon) = path.canonicalize() {
        return canon;
    }
    let lex = lexical_normalize(path);
    if let Ok(canon) = lex.canonicalize() {
        return canon;
    }
    let mut suffix = Vec::new();
    let mut cursor = lex.as_path();
    while let Some(name) = cursor.file_name() {
        suffix.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        if !parent.as_os_str().is_empty()
            && let Ok(mut canon) = parent.canonicalize()
        {
            for part in suffix.into_iter().rev() {
                canon.push(part);
            }
            return canon;
        }
        cursor = parent;
    }
    lex
}

/// Return `true` when `candidate` is equal to or nested inside `data_dir`.
///
/// Canonicalizes both paths (or their deepest existing ancestor after lexical
/// normalization) to defeat symlinks and `..` traversal even when intermediate
/// or leaf path segments do not exist on disk.
pub fn is_under_data_dir(candidate: &Path, data_dir: &Path) -> bool {
    let norm_data = normalize_resolving_ancestors(data_dir);
    let norm_cand = normalize_resolving_ancestors(candidate);

    if norm_cand.starts_with(&norm_data) {
        return true;
    }

    // On Windows (or when comparing Windows-style paths in cross-platform tests),
    // also compare case-insensitively with normalized separators.
    let data_str = norm_data
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let cand_str = norm_cand
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if data_str.is_empty() {
        return false;
    }
    cand_str == data_str
        || cand_str
            .strip_prefix(&data_str)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Normalize a raw directory or `...\RTSS.exe` string into its directory path.
fn normalize_rtss_dir_candidate(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    let looks_like_exe = path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("RTSS.exe"));
    if looks_like_exe || path.is_file() {
        path.parent().map(Path::to_path_buf)
    } else {
        Some(path)
    }
}

/// Validate an optional user-supplied external RTSS path, rejecting anything
/// located inside `data_dir`.
pub fn validate_custom_external_rtss_path(raw: &str, data_dir: &Path) -> Result<Option<PathBuf>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let Some(dir) = normalize_rtss_dir_candidate(trimmed) else {
        return Ok(None);
    };
    if is_under_data_dir(&dir, data_dir) {
        bail!(
            "Refusing RTSS path inside Irori's data directory ({})",
            data_dir.display()
        );
    }
    Ok(Some(dir))
}

/// Pure external RTSS directory resolver used by [`detect_external_rtss_dir`]
/// and offline unit tests.
///
/// Priority order:
/// 1. Optional user-configured `custom_path`
/// 2. Windows registry values (`InstallDir`, `InstallPath`)
/// 3. Standard `Program Files (x86)` / `Program Files` install directories
///
/// Any candidate residing inside `data_dir` is explicitly rejected.
pub fn resolve_external_rtss_dir_from_candidates(
    custom_path: &str,
    registry_values: &[String],
    program_files_dirs: &[PathBuf],
    data_dir: &Path,
) -> Option<PathBuf> {
    let accept = |dir: PathBuf| -> Option<PathBuf> {
        if is_under_data_dir(&dir, data_dir) {
            tracing::debug!(
                path = %dir.display(),
                "ignoring RTSS candidate inside Irori data directory"
            );
            return None;
        }
        is_valid_rtss_dir(&dir).then_some(dir)
    };

    if let Some(dir) = normalize_rtss_dir_candidate(custom_path).and_then(accept) {
        return Some(dir);
    }

    for raw in registry_values {
        if let Some(dir) = normalize_rtss_dir_candidate(raw).and_then(accept) {
            return Some(dir);
        }
    }

    for base in program_files_dirs {
        let candidate = base.join("RivaTuner Statistics Server");
        if let Some(dir) = accept(candidate) {
            return Some(dir);
        }
    }

    None
}

/// Detect an existing external, user-managed RTSS installation directory.
///
/// Reads `HKLM\SOFTWARE\WOW6432Node\Unwinder\RTSS` and
/// `HKLM\SOFTWARE\Unwinder\RTSS` (`InstallDir` and `InstallPath`), falling back
/// to `ProgramFiles(x86)` and `ProgramFiles`. Any path under
/// `Paths::get().data_dir()` is rejected.
pub fn detect_external_rtss_dir(custom_path: &str) -> Option<PathBuf> {
    let data_dir = &Paths::get().data;
    let registry_values = read_rtss_registry_values();
    let program_files = read_program_files_dirs();
    resolve_external_rtss_dir_from_candidates(
        custom_path,
        &registry_values,
        &program_files,
        data_dir,
    )
}

#[cfg(target_os = "windows")]
fn read_rtss_registry_values() -> Vec<String> {
    use windows_registry::LOCAL_MACHINE;

    let mut out = Vec::new();
    for subkey in [
        r"SOFTWARE\WOW6432Node\Unwinder\RTSS",
        r"SOFTWARE\Unwinder\RTSS",
    ] {
        let Ok(key) = LOCAL_MACHINE.open(subkey) else {
            continue;
        };
        for value_name in ["InstallDir", "InstallPath"] {
            if let Ok(raw) = key.get_string(value_name) {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
        }
    }
    out
}

#[cfg(not(target_os = "windows"))]
fn read_rtss_registry_values() -> Vec<String> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn read_program_files_dirs() -> Vec<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(target_os = "windows"))]
fn read_program_files_dirs() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_fake_rtss(dir: &Path) {
        std::fs::create_dir_all(dir).expect("create fake rtss dir");
        std::fs::write(dir.join("RTSS.exe"), b"MZ-fake").expect("write fake RTSS.exe");
    }

    #[test]
    fn detects_registry_install_dir_and_install_path_file() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("irori-data");
        std::fs::create_dir_all(&data_dir).expect("data dir");

        let reg_dir = tmp.path().join("ext-rtss-dir");
        create_fake_rtss(&reg_dir);

        // InstallDir (directory path)
        let found_dir = resolve_external_rtss_dir_from_candidates(
            "",
            &[reg_dir.to_string_lossy().into_owned()],
            &[],
            &data_dir,
        );
        assert_eq!(found_dir.as_deref(), Some(reg_dir.as_path()));

        // InstallPath (full path to RTSS.exe, even quoted)
        let exe_str = format!("\"{}\"", reg_dir.join("RTSS.exe").display());
        let found_exe = resolve_external_rtss_dir_from_candidates("", &[exe_str], &[], &data_dir);
        assert_eq!(found_exe.as_deref(), Some(reg_dir.as_path()));
    }

    #[test]
    fn falls_back_to_program_files_when_registry_missing_or_points_into_data_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("irori-data");
        let stale_managed = data_dir.join("tools").join("rtss");
        create_fake_rtss(&stale_managed);

        let pf_x86 = tmp.path().join("Program Files (x86)");
        let ext_rtss = pf_x86.join("RivaTuner Statistics Server");
        create_fake_rtss(&ext_rtss);

        // Stale registry pointing into Irori's old managed folder must be rejected
        // and fall through cleanly to Program Files (x86).
        let stale_reg_exe = stale_managed
            .join("RTSS.exe")
            .to_string_lossy()
            .into_owned();
        let found = resolve_external_rtss_dir_from_candidates(
            "",
            &[stale_reg_exe],
            std::slice::from_ref(&pf_x86),
            &data_dir,
        );
        assert_eq!(found.as_deref(), Some(ext_rtss.as_path()));

        // When no valid external installation exists, stale managed copy is still rejected.
        let none_found = resolve_external_rtss_dir_from_candidates(
            &stale_managed.to_string_lossy(),
            &[stale_managed.to_string_lossy().into_owned()],
            &[],
            &data_dir,
        );
        assert_eq!(none_found, None);
    }

    #[test]
    fn rejects_paths_inside_irori_data_dir_including_traversal() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let data_dir = tmp.path().join("irori-data");
        let nested = data_dir.join("tools").join("rtss");
        create_fake_rtss(&nested);

        assert!(is_under_data_dir(&nested, &data_dir));
        assert!(is_under_data_dir(&data_dir, &data_dir));
        let traversal = tmp
            .path()
            .join("other")
            .join("..")
            .join("irori-data")
            .join("tools")
            .join("rtss");
        assert!(is_under_data_dir(&traversal, &data_dir));

        let err = validate_custom_external_rtss_path(&nested.to_string_lossy(), &data_dir)
            .expect_err("must reject path inside Irori data dir");
        assert!(format!("{err:#}").contains("data directory"));

        let ext = tmp.path().join("external-rtss");
        create_fake_rtss(&ext);
        assert!(!is_under_data_dir(&ext, &data_dir));
        let ok = validate_custom_external_rtss_path(&ext.to_string_lossy(), &data_dir)
            .expect("external path accepted");
        assert_eq!(ok.as_deref(), Some(ext.as_path()));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_traversal_and_nonexistent_descendant_under_symlinked_root() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let real_root = tmp.path().join("real-root");
        let data_dir = real_root.join("irori-data");
        let nested = data_dir.join("tools").join("rtss");
        create_fake_rtss(&nested);

        let link_root = tmp.path().join("link-root");
        std::os::unix::fs::symlink(&real_root, &link_root).expect("create symlink root");

        let link_data = link_root.join("irori-data");
        let traversal = link_root
            .join("nonexistent-sibling")
            .join("..")
            .join("irori-data")
            .join("tools")
            .join("rtss");
        assert!(is_under_data_dir(&traversal, &link_data));
        assert!(is_under_data_dir(&traversal, &data_dir));

        let future_child = link_data.join("future").join("rtss");
        assert!(is_under_data_dir(&future_child, &data_dir));
        assert!(is_under_data_dir(&future_child, &link_data));
    }
}
