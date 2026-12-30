//! Executable selection for Game Jolt installs: prefers Game Jolt's official
//! `launchOptions.executable_path` (validated inside the install folder), then
//! falls back to [`irori_core_io::exe_detect`].

use std::path::{Component, Path, PathBuf};

use irori_core::{DetectOptions, DetectResult, ExecutableSource, InstallPlatform};

use crate::records::InstalledRecord;

/// Validate a Game Jolt `launchOptions.executable_path` relative to `root`,
/// rejecting path traversal (`..`, absolute paths, drive prefixes) and verifying
/// the target exists inside `root`.
pub(crate) fn resolve_launch_option(root: &Path, raw: &str) -> Option<String> {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() {
        return None;
    }
    let rel = Path::new(&normalized);
    if rel.is_absolute() {
        return None;
    }
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        return None;
    }
    let candidate = root.join(&clean);
    if candidate.exists() {
        return Some(clean.to_string_lossy().replace('\\', "/"));
    }
    None
}

/// Run the shared heuristic executable detector for a Game Jolt folder.
pub(crate) fn detect_executable(
    root: &Path,
    platform: InstallPlatform,
    title: &str,
) -> DetectResult {
    let opts = DetectOptions::for_platform(platform).with_title(title);
    irori_core_io::exe_detect::detect(root, &opts)
}

/// Apply automatic detection results to `rec`.
pub(crate) fn apply_detection(rec: &mut InstalledRecord, detected: &DetectResult) {
    if let Some(best) = &detected.best {
        rec.executable = best.rel_string();
        rec.executable_source = best.source;
        rec.executable_ambiguous = detected.is_ambiguous();
    } else {
        rec.executable.clear();
        rec.executable_source = ExecutableSource::Unknown;
        rec.executable_ambiguous = false;
    }
    rec.executable_user_chosen = false;
}

/// Apply an explicit user choice to `rec`.
pub(crate) fn apply_user_choice(rec: &mut InstalledRecord, chosen: String) {
    let rel = Path::new(&chosen)
        .strip_prefix(&rec.install_path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or(chosen);
    rec.executable = rel;
    rec.executable_source = ExecutableSource::UserChosen;
    rec.executable_ambiguous = false;
    rec.executable_user_chosen = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_option_validates_inside_root_and_rejects_traversal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let exe = dir.path().join("Sub/Game.exe");
        std::fs::create_dir_all(exe.parent().expect("parent")).expect("mkdir");
        std::fs::write(&exe, b"MZ").expect("write");

        assert_eq!(
            resolve_launch_option(dir.path(), r"Sub\Game.exe").as_deref(),
            Some("Sub/Game.exe")
        );
        assert_eq!(resolve_launch_option(dir.path(), "../outside.exe"), None);
        assert_eq!(resolve_launch_option(dir.path(), "/bin/sh"), None);
        assert_eq!(resolve_launch_option(dir.path(), "Missing.exe"), None);
    }
}
