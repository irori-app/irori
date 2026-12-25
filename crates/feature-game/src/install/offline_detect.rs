//! Snapshot and post-installer folder/executable detection for [`super::offline`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{GameId, HostPlatform, InstallPlatform, Runner};
use irori_ui::store_ports::sideload::{
    DetectionOutcome, InstalledCandidate, PrefixDirSnapshot, PrefixSnapshot, SideloadPort,
    has_gog_product_info, normalize_detected_install_folder,
};

const TAR_EXTS: &[&str] = &[
    ".tar",
    ".tar.gz",
    ".tgz",
    ".tar.xz",
    ".txz",
    ".tar.zst",
    ".tzst",
    ".tar.bz2",
    ".tbz2",
    ".tbz",
    ".tar.lzma",
    ".tlz",
    ".tar.lz",
];

/// Baseline captured before an offline installer runs: the Wine prefix
/// snapshot, existing game folders in `drive_c` (catches DOSBox/ScummVM games
/// whose runtime binaries are skipped by `.exe` filters), and existing folders
/// inside the chosen library install folder.
#[derive(Debug, Default, Clone)]
pub(super) struct OfflineSnapshot {
    prefix: PrefixSnapshot,
    dirs: PrefixDirSnapshot,
}

/// Context of an offline installer started from [`super::InstallSheet`].
#[derive(Debug, Clone)]
pub(super) struct OfflineRun {
    pub(super) prefix: PathBuf,
    pub(super) container_dir: Option<PathBuf>,
    pub(super) installer: PathBuf,
    pub(super) log_file: Option<PathBuf>,
    pub(super) snapshot: Arc<OfflineSnapshot>,
}

/// One detected installation folder and its top-ranked executable (if any).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DetectedInstall {
    pub(super) folder: PathBuf,
    pub(super) executable: Option<PathBuf>,
    pub(super) args: String,
}

impl DetectedInstall {
    pub(super) fn from_folder(folder: PathBuf) -> Self {
        Self {
            folder,
            executable: None,
            args: String::new(),
        }
    }
}

/// Whether the install modal should offer "Run Installer" for a game.
pub(super) fn can_run_offline_installer_for(runner: Runner, platform: InstallPlatform) -> bool {
    runner.manages_installs()
        && !matches!(
            runner,
            Runner::Xbox | Runner::BattleNet | Runner::Sideload | Runner::Emulation
        )
        && platform != InstallPlatform::Browser
}

/// Returns the target platform when `installer` should be unpacked natively by
/// the store's offline installer pipeline (`InstallRequest.installer`) instead
/// of launched inside a Wine prefix.
pub(super) fn native_installer_platform(
    runner: Runner,
    platform: InstallPlatform,
    installer: &Path,
) -> Option<InstallPlatform> {
    native_installer_platform_on(HostPlatform::current(), runner, platform, installer)
}

fn ends_with_any(lower_name: &str, exts: &[&str]) -> bool {
    exts.iter().any(|ext| lower_name.ends_with(ext))
}

pub(super) fn native_installer_platform_on(
    host: HostPlatform,
    runner: Runner,
    platform: InstallPlatform,
    installer: &Path,
) -> Option<InstallPlatform> {
    if host == HostPlatform::Windows {
        return None;
    }
    let name = installer
        .file_name()?
        .to_string_lossy()
        .to_ascii_lowercase();
    if name.is_empty() || ends_with_any(&name, &[".exe", ".msi", ".bat", ".cmd", ".com"]) {
        return None;
    }
    match runner {
        // GOG Linux `.sh` MojoSetup installers unpack natively via `GogStore::install_from_installer`.
        Runner::Gog => {
            (name.ends_with(".sh") && !name.starts_with("patch_")).then_some(InstallPlatform::Linux)
        }
        Runner::Zoom | Runner::Itch | Runner::GameJolt | Runner::Recomp => {
            if host == HostPlatform::Mac
                && platform == InstallPlatform::Mac
                && (ends_with_any(&name, &[".dmg", ".zip", ".7z", ".rar"])
                    || ends_with_any(&name, TAR_EXTS))
            {
                return Some(InstallPlatform::Mac);
            }
            if ends_with_any(&name, &[".sh", ".run", ".appimage"])
                || ends_with_any(&name, TAR_EXTS)
                || platform == InstallPlatform::Linux
            {
                return Some(InstallPlatform::Linux);
            }
            None
        }
        _ => None,
    }
}

impl OfflineSnapshot {
    pub(super) fn capture(
        sideload: Option<&Arc<dyn SideloadPort>>,
        prefix: &Path,
        container_dir: Option<&Path>,
    ) -> Self {
        Self {
            prefix: sideload
                .map(|s| s.capture_prefix_snapshot(prefix, None))
                .unwrap_or_default(),
            dirs: PrefixDirSnapshot::capture(prefix, container_dir),
        }
    }
}

fn sort_by_title(dirs: &mut [PathBuf], wanted: &str) {
    irori_core::util::sort_by(dirs, |a, b| {
        title_similarity(wanted, &folder_name(b))
            .cmp(&title_similarity(wanted, &folder_name(a)))
            .then_with(|| a.cmp(b))
    });
}

/// Detect newly installed game folders (and their primary executables) after an
/// offline installer finishes.
pub(super) fn detect_installed_folders(
    sideload: Option<&Arc<dyn SideloadPort>>,
    run: &OfflineRun,
    id: &GameId,
    title: &str,
) -> Vec<DetectedInstall> {
    let mut installs = Vec::new();
    let mut seen = HashSet::new();
    let mut push_unique = |mut entry: DetectedInstall| {
        if let Some((folder, key)) = normalize_detected_install_folder(
            entry.folder,
            id,
            &run.prefix,
            run.container_dir.as_deref(),
        ) && seen.insert(key)
        {
            entry.folder = folder;
            installs.push(entry);
        }
    };

    let mut push_candidate = |c: InstalledCandidate| {
        if let Some(folder) = c
            .install_folder
            .or_else(|| c.executable.parent().map(Path::to_path_buf))
        {
            push_unique(DetectedInstall {
                folder,
                executable: Some(c.executable),
                args: c.args,
            });
        }
    };
    if let Some(port) = sideload {
        match port.detect_installed_executables(
            &run.prefix,
            title,
            &run.installer,
            None,
            &run.snapshot.prefix,
        ) {
            DetectionOutcome::Picked(c) => push_candidate(c),
            DetectionOutcome::Ambiguous(list) => list.into_iter().for_each(push_candidate),
            DetectionOutcome::None => {}
        }
    }

    let wanted = squash(title);
    let mut new_prefix_dirs = run.snapshot.dirs.new_prefix_game_dirs(&run.prefix);
    sort_by_title(&mut new_prefix_dirs, &wanted);
    for dir in new_prefix_dirs {
        push_unique(DetectedInstall::from_folder(dir));
    }

    if let Some(container) = run.container_dir.as_deref() {
        let mut new_dirs = run.snapshot.dirs.new_container_dirs(container);
        sort_by_title(&mut new_dirs, &wanted);
        for dir in new_dirs {
            let best = sideload.and_then(|port| {
                match port.detect_installed_executables(
                    &run.prefix,
                    title,
                    &run.installer,
                    Some(&dir),
                    &run.snapshot.prefix,
                ) {
                    DetectionOutcome::Picked(c) => Some(c),
                    DetectionOutcome::Ambiguous(mut list) => {
                        (!list.is_empty()).then(|| list.remove(0))
                    }
                    DetectionOutcome::None => None,
                }
            });
            push_unique(DetectedInstall {
                folder: dir,
                executable: best.as_ref().map(|c| c.executable.clone()),
                args: best.map(|c| c.args).unwrap_or_default(),
            });
        }
    }

    if id.runner == Runner::Gog {
        let gog_matches: Vec<DetectedInstall> = installs
            .iter()
            .filter(|item| has_gog_product_info(&item.folder, &id.app_name))
            .cloned()
            .collect();
        if !gog_matches.is_empty() {
            return gog_matches;
        }
    }

    installs
}

/// Value written to per-game `targetExe` when a store import leaves the
/// executable unset: relative to `folder` when inside it, else the full path.
pub(super) fn target_exe_value(folder: &Path, executable: &Path) -> String {
    executable
        .strip_prefix(folder)
        .unwrap_or(executable)
        .to_string_lossy()
        .into_owned()
}

/// Whether `runner` benefits from a fallback `targetExe` override when its
/// `import` call registered the folder without detecting an executable.
pub(super) fn uses_target_exe_fallback(runner: Runner) -> bool {
    matches!(
        runner,
        Runner::Zoom | Runner::Itch | Runner::GameJolt | Runner::Recomp
    )
}

pub(super) fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn squash(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn title_similarity(wanted: &str, name: &str) -> u8 {
    let candidate = squash(name);
    if wanted.is_empty() || candidate.is_empty() {
        0
    } else if candidate == wanted {
        3
    } else if wanted.contains(&candidate) || candidate.contains(wanted) {
        2
    } else if wanted.len() >= 3
        && candidate.len() >= 3
        && wanted.chars().take(3).eq(candidate.chars().take(3))
    {
        1
    } else {
        0
    }
}

/// Human-friendly display path for a detected install folder, relative to the
/// prefix's `drive_c` when inside it.
pub(super) fn folder_display(folder: &Path, prefix: &Path) -> String {
    for base in [
        prefix.join("pfx/drive_c"),
        prefix.join("drive_c"),
        prefix.to_path_buf(),
    ] {
        if let Ok(rel) = folder.strip_prefix(&base)
            && !rel.as_os_str().is_empty()
        {
            return rel.display().to_string();
        }
    }
    folder.display().to_string()
}
