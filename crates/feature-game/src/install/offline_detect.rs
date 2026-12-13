//! Snapshot and post-installer folder/executable detection for [`super::offline`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{GameId, HostPlatform, InstallPlatform, Runner};
use irori_sideload::scan::{
    DetectionOutcome, InstalledCandidate, PrefixSnapshot, detect_installed_executables,
};

/// Baseline captured before an offline installer runs: the Wine prefix
/// snapshot, existing game folders in `drive_c` (catches DOSBox/ScummVM games
/// whose runtime binaries are skipped by `.exe` filters), and existing folders
/// inside the chosen library install folder.
#[derive(Debug, Default, Clone)]
pub(super) struct OfflineSnapshot {
    prefix: PrefixSnapshot,
    prefix_game_dirs: HashSet<PathBuf>,
    container_dirs: HashSet<PathBuf>,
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
        && !matches!(runner, Runner::Xbox | Runner::Sideload | Runner::Emulation)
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
    if name.is_empty() || is_windows_installer_name(&name) {
        return None;
    }
    match runner {
        // GOG Linux `.sh` MojoSetup installers are shell-wrapped ZIP archives
        // unpacked natively by `GogStore::install_from_installer`.
        Runner::Gog => {
            (name.ends_with(".sh") && !name.starts_with("patch_")).then_some(InstallPlatform::Linux)
        }
        Runner::Zoom | Runner::Itch | Runner::GameJolt | Runner::Recomp => {
            if host == HostPlatform::Mac
                && platform == InstallPlatform::Mac
                && (name.ends_with(".dmg") || is_archive_name(&name))
            {
                return Some(InstallPlatform::Mac);
            }
            if is_linux_installer_name(&name) {
                return Some(InstallPlatform::Linux);
            }
            (platform == InstallPlatform::Linux).then_some(InstallPlatform::Linux)
        }
        _ => None,
    }
}

fn is_windows_installer_name(lower_name: &str) -> bool {
    [".exe", ".msi", ".bat", ".cmd", ".com"]
        .iter()
        .any(|ext| lower_name.ends_with(ext))
}

fn is_linux_installer_name(lower_name: &str) -> bool {
    [
        ".sh",
        ".run",
        ".appimage",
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
    ]
    .iter()
    .any(|ext| lower_name.ends_with(ext))
}

fn is_archive_name(lower_name: &str) -> bool {
    [
        ".zip",
        ".7z",
        ".rar",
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
    ]
    .iter()
    .any(|ext| lower_name.ends_with(ext))
}

impl OfflineSnapshot {
    pub(super) fn capture(prefix: &Path, container_dir: Option<&Path>) -> Self {
        Self {
            prefix: PrefixSnapshot::capture(prefix, None),
            prefix_game_dirs: prefix_container_roots(prefix)
                .into_iter()
                .flat_map(|root| snapshot_subdirs(&root))
                .collect(),
            container_dirs: container_dir.map(snapshot_subdirs).unwrap_or_default(),
        }
    }
}

fn wine_root(prefix: &Path) -> Option<PathBuf> {
    if prefix.join("drive_c").is_dir() {
        Some(prefix.to_path_buf())
    } else {
        let pfx = prefix.join("pfx");
        pfx.join("drive_c").is_dir().then_some(pfx)
    }
}

fn prefix_container_roots(prefix: &Path) -> Vec<PathBuf> {
    let Some(root) = wine_root(prefix) else {
        return Vec::new();
    };
    direct_subdirs(&root.join("drive_c"))
        .into_iter()
        .filter(|p| {
            matches!(
                folder_name(p).to_ascii_lowercase().as_str(),
                "gog games" | "games" | "program files" | "program files (x86)"
            )
        })
        .collect()
}

fn is_wine_builtin_dir(lower_name: &str) -> bool {
    matches!(
        lower_name,
        "common files"
            | "internet explorer"
            | "windows media player"
            | "windows mail"
            | "windows nt"
            | "windows defender"
            | "windows photo viewer"
            | "windows portable devices"
            | "windows sidebar"
            | "msbuild"
            | "reference assemblies"
            | "wine"
    )
}

fn direct_subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .map(|e| e.path())
        .collect()
}

fn snapshot_subdirs(dir: &Path) -> HashSet<PathBuf> {
    direct_subdirs(dir)
        .into_iter()
        .map(|p| canonical_or_self(&p))
        .collect()
}

fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn new_nonempty_subdirs(dir: &Path, existing: &HashSet<PathBuf>) -> Vec<PathBuf> {
    direct_subdirs(dir)
        .into_iter()
        .filter(|p| !existing.contains(&canonical_or_self(p)) && has_any_entry(p))
        .collect()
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
    run: &OfflineRun,
    id: &GameId,
    title: &str,
) -> Vec<DetectedInstall> {
    let mut installs: Vec<DetectedInstall> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut push_unique = |mut entry: DetectedInstall| {
        entry.folder =
            normalize_install_folder(entry.folder, id, &run.prefix, run.container_dir.as_deref());
        if entry.folder.is_dir() && seen.insert(canonical_or_self(&entry.folder)) {
            installs.push(entry);
        }
    };

    let outcome = detect_installed_executables(
        &run.prefix,
        title,
        &run.installer,
        None,
        &run.snapshot.prefix,
    );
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
    match outcome {
        DetectionOutcome::Picked(c) => push_candidate(c),
        DetectionOutcome::Ambiguous(list) => list.into_iter().for_each(push_candidate),
        DetectionOutcome::None => {}
    }

    let wanted = squash(title);

    // Newly created folders in `drive_c/{GOG Games,Games,Program Files*}`,
    // catching DOSBox/ScummVM installs whose executables are skipped above.
    let mut new_prefix_dirs: Vec<PathBuf> = prefix_container_roots(&run.prefix)
        .into_iter()
        .flat_map(|root| new_nonempty_subdirs(&root, &run.snapshot.prefix_game_dirs))
        .filter(|p| !is_wine_builtin_dir(&folder_name(p).to_ascii_lowercase()))
        .collect();
    sort_by_title(&mut new_prefix_dirs, &wanted);
    for dir in new_prefix_dirs {
        push_unique(DetectedInstall::from_folder(dir));
    }

    if let Some(container) = run.container_dir.as_deref().filter(|d| d.is_dir()) {
        let mut new_dirs = new_nonempty_subdirs(container, &run.snapshot.container_dirs);
        sort_by_title(&mut new_dirs, &wanted);
        for dir in new_dirs {
            let best = match detect_installed_executables(
                &run.prefix,
                title,
                &run.installer,
                Some(&dir),
                &run.snapshot.prefix,
            ) {
                DetectionOutcome::Picked(c) => Some(c),
                DetectionOutcome::Ambiguous(mut list) => (!list.is_empty()).then(|| list.remove(0)),
                DetectionOutcome::None => None,
            };
            push_unique(DetectedInstall {
                folder: dir,
                executable: best.as_ref().map(|c| c.executable.clone()),
                args: best.map(|c| c.args).unwrap_or_default(),
            });
        }
    }

    // For GOG games, prefer any folder that carries `goggame-<id>.info`.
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

fn has_any_entry(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

fn has_gog_product_info(dir: &Path, app_name: &str) -> bool {
    let info = format!("goggame-{app_name}.info");
    dir.join(&info).is_file()
        || dir.join("game").join(&info).is_file()
        || dir.join("Contents/Resources").join(&info).is_file()
}

/// Promote a detected runtime/binary subfolder (`DOSBOX/`, `ScummVM/`, `bin/`,
/// etc.) back up to its enclosing game directory so store importers see the
/// game root (`goggame-*.info`, DOSBox `.conf` files, game assets).
fn normalize_install_folder(
    mut folder: PathBuf,
    id: &GameId,
    prefix: &Path,
    container_dir: Option<&Path>,
) -> PathBuf {
    let is_stop_root = |p: &Path| {
        let canon = canonical_or_self(p);
        canon == canonical_or_self(prefix)
            || container_dir.is_some_and(|c| canon == canonical_or_self(c))
            || matches!(
                folder_name(p).to_ascii_lowercase().as_str(),
                "drive_c"
                    | "games"
                    | "gog games"
                    | "program files"
                    | "program files (x86)"
                    | "users"
            )
    };

    if id.runner == Runner::Gog && !has_gog_product_info(&folder, &id.app_name) {
        let mut cursor = folder.as_path();
        for _ in 0..3 {
            let Some(parent) = cursor.parent().filter(|p| !is_stop_root(p)) else {
                break;
            };
            if has_gog_product_info(parent, &id.app_name) {
                return parent.to_path_buf();
            }
            cursor = parent;
        }
    }

    for _ in 0..2 {
        let lower = folder_name(&folder).to_ascii_lowercase();
        let runtime_sub = matches!(
            lower.as_str(),
            "dosbox" | "scummvm" | "bin" | "bin64" | "bin32" | "win64" | "win32" | "x64" | "x86"
        );
        let Some(parent) = runtime_sub
            .then(|| folder.parent())
            .flatten()
            .filter(|p| !is_stop_root(p))
        else {
            break;
        };
        folder = parent.to_path_buf();
    }

    folder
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
