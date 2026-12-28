//! Starting-directory resolution for per-game executable pickers and bounded
//! scanning of candidate executables inside a game's install folder.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use irori_core::{GameId, GameInfo, HostPlatform, InstallPlatform, Runner};

use crate::Backend;

const MAX_SCAN_DEPTH: usize = 3;
const MAX_VISITED_ENTRIES: usize = 2_000;
const MAX_CANDIDATES: usize = 30;

const IGNORED_DIRS: &[&str] = &[
    "_commonredist",
    "redist",
    "directx",
    "vcredist",
    "prereq",
    "installers",
    "support",
    "crashhandler",
    "easyanticheat",
    "battleye",
    ".git",
    "__pycache__",
    "node_modules",
];

const IGNORED_NAME_SUBSTRINGS: &[&str] = &[
    "unins",
    "setup",
    "install",
    "vcredist",
    "dxsetup",
    "ueprereq",
    "crashreport",
    "crashhandler",
    "unitycrashhandler",
    "redist",
    "easyanticheat",
    "battleye",
    "launcherhelper",
    "updater",
    "dotnet",
    "physx",
    "openal",
];

const PRIORITY_LOADERS: &[&str] = &[
    "skse",
    "f4se",
    "nvse",
    "obse",
    "sfse",
    "fose",
    "mwse",
    "smapi",
    "smokeloader",
    "-shipping.exe",
];

/// A launchable executable discovered inside a game's install folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameExecutableCandidate {
    /// Absolute path on disk.
    pub absolute: PathBuf,
    /// Forward-slash relative path inside the game's install folder.
    pub relative: String,
    /// True when this candidate matches the store's default executable.
    pub is_store_default: bool,
}

/// Inputs used to resolve the best starting folder for a game's executable
/// file picker.
#[derive(Debug, Clone, Default)]
pub struct ExeStartDirInput {
    pub target_exe: String,
    pub store_executable: String,
    pub install_path: Option<PathBuf>,
    pub uses_wine: bool,
    pub wine_prefix: Option<PathBuf>,
    pub steam_proton_prefix: Option<PathBuf>,
}

/// Resolve the most helpful existing starting folder for a game's executable
/// picker:
/// 1. Parent folder of the current `targetExe` override.
/// 2. Parent folder of the game's store executable.
/// 3. The game's install folder.
/// 4. For Windows games running under Wine/Proton, the prefix's `drive_c`
///    (falling back to the prefix root if `drive_c` is not initialized yet).
fn resolve_exe_start_dir(input: &ExeStartDirInput) -> Option<PathBuf> {
    if let Some(dir) = resolve_exe_parent(&input.target_exe, input.install_path.as_deref()) {
        return Some(dir);
    }
    if let Some(dir) = resolve_exe_parent(&input.store_executable, input.install_path.as_deref()) {
        return Some(dir);
    }
    if let Some(install) = input.install_path.as_ref().filter(|p| p.is_dir()) {
        return Some(install.clone());
    }
    if input.uses_wine {
        if let Some(pfx) = &input.steam_proton_prefix
            && let Some(dir) = existing_prefix_start_dir(pfx)
        {
            return Some(dir);
        }
        if let Some(prefix) = &input.wine_prefix
            && let Some(dir) = existing_prefix_start_dir(prefix)
        {
            return Some(dir);
        }
    }
    None
}

/// Resolve a configured or store executable string against an optional install
/// root, handling `~` expansion and Windows backslashes.
pub fn resolve_game_exe_path(raw: &str, install_path: Option<&Path>) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if cfg!(windows) {
        trimmed.to_owned()
    } else {
        trimmed.replace('\\', "/")
    };
    let expanded = irori_core::paths::expand_home(&normalized);
    if expanded.is_absolute() {
        Some(expanded)
    } else {
        install_path.map(|root| root.join(expanded))
    }
}

fn resolve_exe_parent(raw: &str, install_path: Option<&Path>) -> Option<PathBuf> {
    let resolved = resolve_game_exe_path(raw, install_path)?;
    if resolved.is_dir() {
        return Some(resolved);
    }
    resolved
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty() && parent.is_dir())
        .map(Path::to_path_buf)
}

fn existing_prefix_start_dir(prefix: &Path) -> Option<PathBuf> {
    let candidates = [
        prefix.join("pfx").join("drive_c"),
        prefix.join("drive_c"),
        prefix.to_path_buf(),
    ];
    candidates.into_iter().find(|dir| dir.is_dir())
}

/// Bounded scan of launchable executables inside `install_dir`, filtering out
/// installers, redistributables, and crash handlers.
fn scan_game_executables(
    install_dir: &Path,
    store_exe: Option<&Path>,
    platform: InstallPlatform,
) -> Vec<GameExecutableCandidate> {
    if !install_dir.is_dir() {
        return Vec::new();
    }

    let store_canonical = store_exe.and_then(|p| std::fs::canonicalize(p).ok());
    let mut found: Vec<GameExecutableCandidate> = Vec::new();
    let mut seen_rel: HashSet<String> = HashSet::new();

    if let Some(exe) = store_exe
        && exe.exists()
        && let Ok(rel) = exe.strip_prefix(install_dir)
    {
        let rel_str = forward_slash_rel(rel);
        if !rel_str.is_empty() {
            seen_rel.insert(rel_str.to_lowercase());
            found.push(GameExecutableCandidate {
                absolute: exe.to_path_buf(),
                relative: rel_str,
                is_store_default: true,
            });
        }
    }

    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((install_dir.to_path_buf(), 0));
    let mut visited = 0usize;

    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_VISITED_ENTRIES {
                break;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                if platform == InstallPlatform::Mac
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                {
                    push_candidate(
                        &path,
                        install_dir,
                        store_exe,
                        store_canonical.as_deref(),
                        &mut seen_rel,
                        &mut found,
                    );
                    continue;
                }
                if depth < MAX_SCAN_DEPTH && !is_ignored_dir(&path) {
                    queue.push_back((path, depth + 1));
                }
                continue;
            }
            if ft.is_file() && is_candidate_executable(&path, platform) {
                push_candidate(
                    &path,
                    install_dir,
                    store_exe,
                    store_canonical.as_deref(),
                    &mut seen_rel,
                    &mut found,
                );
            }
        }
        if visited > MAX_VISITED_ENTRIES {
            break;
        }
    }

    found.sort_by_key(rank_key);
    found.truncate(MAX_CANDIDATES);
    found
}

fn push_candidate(
    path: &Path,
    install_dir: &Path,
    store_exe: Option<&Path>,
    store_canonical: Option<&Path>,
    seen_rel: &mut HashSet<String>,
    found: &mut Vec<GameExecutableCandidate>,
) {
    let Ok(rel) = path.strip_prefix(install_dir) else {
        return;
    };
    let rel_str = forward_slash_rel(rel);
    if rel_str.is_empty() || !seen_rel.insert(rel_str.to_lowercase()) {
        return;
    }
    let is_store_default = store_exe.is_some_and(|s| s == path)
        || store_canonical
            .is_some_and(|sc| std::fs::canonicalize(path).ok().as_deref() == Some(sc));
    found.push(GameExecutableCandidate {
        absolute: path.to_path_buf(),
        relative: rel_str,
        is_store_default,
    });
}

fn forward_slash_rel(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn is_ignored_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    IGNORED_DIRS.iter().any(|ignored| name == *ignored)
}

fn is_candidate_executable(path: &Path, platform: InstallPlatform) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.is_empty() || IGNORED_NAME_SUBSTRINGS.iter().any(|w| name.contains(w)) {
        return false;
    }
    match platform {
        InstallPlatform::Windows => name.ends_with(".exe"),
        InstallPlatform::Mac => {
            name.ends_with(".sh")
                || (cfg!(unix)
                    && irori_core::util::is_executable(path)
                    && !has_non_exec_extension(&name))
        }
        InstallPlatform::Linux => {
            name.ends_with(".sh")
                || name.ends_with(".x86_64")
                || name.ends_with(".x86")
                || name.ends_with(".appimage")
                || (cfg!(unix)
                    && irori_core::util::is_executable(path)
                    && !has_non_exec_extension(&name))
        }
        InstallPlatform::Browser => false,
    }
}

fn has_non_exec_extension(lower_name: &str) -> bool {
    lower_name.contains(".so")
        || [
            ".dll", ".exe", ".txt", ".cfg", ".ini", ".json", ".xml", ".pak", ".log", ".md", ".png",
            ".jpg", ".svg", ".pdf",
        ]
        .iter()
        .any(|ext| lower_name.ends_with(ext))
}

fn rank_key(c: &GameExecutableCandidate) -> (u8, usize, String) {
    let lower = c.relative.to_lowercase();
    let filename = lower.rsplit('/').next().unwrap_or(&lower);
    let depth = c.relative.bytes().filter(|&b| b == b'/').count();
    let tier = if PRIORITY_LOADERS.iter().any(|p| filename.contains(p)) {
        0
    } else if c.is_store_default {
        1
    } else if depth == 0 {
        2
    } else {
        3
    };
    (tier, depth, lower)
}

fn start_dir_input_for(backend: &Backend, id: &GameId, game: &GameInfo) -> ExeStartDirInput {
    let app = backend.settings.app();
    let settings = backend.settings.game(id);
    let install_path = game.install_path();
    let store_executable = game
        .install
        .as_ref()
        .map(|i| i.executable.clone())
        .unwrap_or_default();
    let platform = game
        .installed_platform()
        .unwrap_or(InstallPlatform::Windows);
    let uses_wine = game.browser_url.is_none()
        && id.runner != Runner::Emulation
        && HostPlatform::current().needs_wine(platform);
    let wine_prefix = uses_wine.then(|| irori_runtime::prefix_path(&app, &settings, game));
    let steam_proton_prefix =
        (uses_wine && cfg!(target_os = "linux") && id.runner == Runner::Steam)
            .then(|| {
                install_path
                    .as_deref()
                    .and_then(|root| irori_runtime::protontricks::prefix_of(root, &game.app_name))
            })
            .flatten();

    ExeStartDirInput {
        target_exe: settings.target_exe,
        store_executable,
        install_path,
        uses_wine,
        wine_prefix,
        steam_proton_prefix,
    }
}

impl Backend {
    /// Resolve the best existing starting directory for a game's executable
    /// file picker without blocking the UI thread.
    pub async fn game_exe_start_dir(&self, id: &GameId) -> Option<PathBuf> {
        let game = self.game(id)?;
        let input = start_dir_input_for(self, id, &game);
        self.spawn_blocking(move || resolve_exe_start_dir(&input))
            .await
            .ok()
            .flatten()
    }

    /// Scan the game's install folder for candidate executables to offer in
    /// the 1-click Executable menu.
    pub async fn game_executables(&self, id: &GameId) -> Vec<GameExecutableCandidate> {
        let Some(game) = self.game(id) else {
            return Vec::new();
        };
        if !game.is_installed || game.browser_url.is_some() || id.runner == Runner::Emulation {
            return Vec::new();
        }
        let Some(install_dir) = game.install_path() else {
            return Vec::new();
        };
        let platform = game
            .installed_platform()
            .unwrap_or(InstallPlatform::Windows);
        let store_exe = game
            .install
            .as_ref()
            .and_then(|i| resolve_game_exe_path(&i.executable, Some(&install_dir)));
        self.spawn_blocking(move || {
            scan_game_executables(&install_dir, store_exe.as_deref(), platform)
        })
        .await
        .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "executables_tests.rs"]
mod tests;
