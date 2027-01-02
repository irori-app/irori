//! Starting-directory resolution for per-game executable pickers and bounded
//! scanning of candidate executables inside a game's install folder.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use irori_core::{GameId, GameInfo, HostPlatform, InstallPlatform, LaunchOption, Runner};
use irori_core_io::launcher_bypass::{
    ExecutableRole, LauncherBypassAction, append_skip_flag, classify_executable_role,
    resolve_launcher_bypass, resolve_launcher_bypass_from_candidates,
};
use irori_settings_schema::GameSettings;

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
    /// Detected role of this executable (direct game, mod loader, editor, launcher).
    pub role: ExecutableRole,
    /// Known skip-launcher CLI flag when bypassing this launcher has no direct exe.
    pub bypass_skip_flag: Option<&'static str>,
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
    game_title: &str,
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
                role: ExecutableRole::Other,
                bypass_skip_flag: None,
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

    let pairs: Vec<(PathBuf, String)> = found
        .iter()
        .map(|c| (c.absolute.clone(), c.relative.clone()))
        .collect();
    let (bypass_direct_rel, bypass_flag_match) =
        match resolve_launcher_bypass_from_candidates(install_dir, store_exe, &pairs, game_title) {
            Some(LauncherBypassAction::DirectExecutable {
                direct_relative, ..
            }) => (Some(direct_relative), None),
            Some(LauncherBypassAction::SkipFlag {
                launcher_relative,
                flag,
            }) => (None, Some((launcher_relative, flag))),
            None => (None, None),
        };
    for candidate in &mut found {
        let is_bypass_target = bypass_direct_rel
            .as_deref()
            .is_some_and(|rel| rel.eq_ignore_ascii_case(&candidate.relative));
        candidate.role = classify_executable_role(&candidate.relative, is_bypass_target);
        if let Some((ref launcher_rel, flag)) = bypass_flag_match
            && candidate.relative.eq_ignore_ascii_case(launcher_rel)
        {
            candidate.bypass_skip_flag = Some(flag);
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
        role: ExecutableRole::Other,
        bypass_skip_flag: None,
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
    let tier = if matches!(
        c.role,
        ExecutableRole::DirectGame | ExecutableRole::ModLoader
    ) || PRIORITY_LOADERS.iter().any(|p| filename.contains(p))
    {
        0
    } else if c.is_store_default {
        1
    } else if c.role == ExecutableRole::SecondaryLauncher {
        4
    } else if depth == 0 {
        2
    } else {
        3
    };
    (tier, depth, lower)
}

pub(crate) fn resolve_bypass_for_game(game: &GameInfo) -> Option<LauncherBypassAction> {
    if !game.is_installed
        || game.browser_url.is_some()
        || game.flatpak_app_id.is_some()
        || game.ms_store_aumid.is_some()
    {
        return None;
    }
    let install_dir = game.install_path()?;
    let platform = game
        .installed_platform()
        .unwrap_or(InstallPlatform::Windows);
    let store_exe = game
        .install
        .as_ref()
        .and_then(|i| resolve_game_exe_path(&i.executable, Some(&install_dir)));
    resolve_launcher_bypass(&install_dir, store_exe.as_deref(), platform, &game.title)
}

pub(crate) fn apply_bypass_to_settings(
    settings: &mut GameSettings,
    action: &LauncherBypassAction,
) -> String {
    match action {
        LauncherBypassAction::DirectExecutable {
            launcher_relative,
            direct_relative,
            direct_absolute,
        } => {
            settings.target_exe = direct_absolute.to_string_lossy().into_owned();
            format!("Secondary launcher bypassed: {launcher_relative} -> {direct_relative}\n")
        }
        LauncherBypassAction::SkipFlag {
            launcher_relative,
            flag,
        } => {
            settings.launcher_args = append_skip_flag(&settings.launcher_args, flag);
            format!("Secondary launcher bypassed: appended {flag} for {launcher_relative}\n")
        }
    }
}

pub(crate) async fn maybe_apply_launcher_bypass(
    backend: &Backend,
    id: &GameId,
    game: &GameInfo,
    option: Option<&LaunchOption>,
    irori_managed: bool,
    settings: &mut GameSettings,
) -> Option<String> {
    if !settings.bypass_launcher
        || !settings.target_exe.trim().is_empty()
        || matches!(option, Some(LaunchOption::AltExe { .. }))
        || !irori_managed
        || id.runner == Runner::Emulation
        || game.browser_url.is_some()
        || game.flatpak_app_id.is_some()
        || game.ms_store_aumid.is_some()
    {
        return None;
    }
    let g = game.clone();
    match backend
        .spawn_blocking(move || resolve_bypass_for_game(&g))
        .await
        .ok()
        .flatten()
    {
        Some(action) => Some(apply_bypass_to_settings(settings, &action)),
        None => Some(
            "Secondary launcher bypass enabled, but no secondary launcher was detected; launching default executable.\n"
                .to_string(),
        ),
    }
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
        let title = game.title.clone();
        self.spawn_blocking(move || {
            scan_game_executables(&install_dir, store_exe.as_deref(), platform, &title)
        })
        .await
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_dir_follows_four_level_cascade() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("Game");
        let bin = install.join("Binaries/Win64");
        let mod_dir = install.join("ModLoader");
        let prefix = tmp.path().join("Prefix");
        let drive_c = prefix.join("pfx/drive_c");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::create_dir_all(&drive_c).unwrap();

        let mut input = ExeStartDirInput {
            target_exe: "ModLoader\\skse64_loader.exe".into(),
            store_executable: "Binaries\\Win64\\Game.exe".into(),
            install_path: Some(install.clone()),
            uses_wine: true,
            wine_prefix: Some(prefix.clone()),
            steam_proton_prefix: None,
        };

        // 1. targetExe override parent wins (including relative path with backslashes).
        assert_eq!(resolve_exe_start_dir(&input), Some(mod_dir));

        // 2. Missing override falls back to store executable parent.
        input.target_exe = "/nonexistent/place/foo.exe".into();
        assert_eq!(resolve_exe_start_dir(&input), Some(bin));

        // 3. Missing store executable falls back to install_path.
        input.store_executable = "MissingSub/Game.exe".into();
        assert_eq!(resolve_exe_start_dir(&input), Some(install));

        // 4. Missing install_path falls back to Proton pfx/drive_c for Wine games.
        input.install_path = Some(tmp.path().join("Gone"));
        assert_eq!(resolve_exe_start_dir(&input), Some(drive_c.clone()));

        // Native games do not fall back to Wine prefix.
        input.uses_wine = false;
        assert_eq!(resolve_exe_start_dir(&input), None);
    }

    #[test]
    fn start_dir_handles_plain_wine_and_steam_proton_prefixes() {
        let tmp = tempfile::tempdir().unwrap();
        let plain = tmp.path().join("PlainWine");
        let plain_c = plain.join("drive_c");
        std::fs::create_dir_all(&plain_c).unwrap();

        let input = ExeStartDirInput {
            uses_wine: true,
            wine_prefix: Some(plain),
            ..Default::default()
        };
        assert_eq!(resolve_exe_start_dir(&input), Some(plain_c));

        let steam_pfx = tmp.path().join("steamapps/compatdata/620/pfx");
        let steam_c = steam_pfx.join("drive_c");
        std::fs::create_dir_all(&steam_c).unwrap();

        let steam_input = ExeStartDirInput {
            uses_wine: true,
            steam_proton_prefix: Some(steam_pfx),
            ..Default::default()
        };
        assert_eq!(resolve_exe_start_dir(&steam_input), Some(steam_c));
    }

    #[test]
    fn scan_filters_junk_and_prioritizes_loaders_and_store_default() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("Binaries/Win64")).unwrap();
        std::fs::create_dir_all(root.join("_CommonRedist/vcredist")).unwrap();
        std::fs::create_dir_all(root.join("a/b/c/d")).unwrap();

        let store_exe = root.join("GameLauncher.exe");
        std::fs::write(&store_exe, b"MZ").unwrap();
        std::fs::write(root.join("skse64_loader.exe"), b"MZ").unwrap();
        std::fs::write(root.join("unins000.exe"), b"MZ").unwrap();
        std::fs::write(root.join("UnityCrashHandler64.exe"), b"MZ").unwrap();
        std::fs::write(root.join("Binaries/Win64/Game-Win64-Shipping.exe"), b"MZ").unwrap();
        std::fs::write(root.join("_CommonRedist/vcredist/vc_redist.x64.exe"), b"MZ").unwrap();
        // Beyond depth 3.
        std::fs::write(root.join("a/b/c/d/too_deep.exe"), b"MZ").unwrap();

        let found = scan_game_executables(root, Some(&store_exe), InstallPlatform::Windows, "Game");
        let rels: Vec<&str> = found.iter().map(|c| c.relative.as_str()).collect();
        assert_eq!(
            rels,
            vec![
                "skse64_loader.exe",
                "Binaries/Win64/Game-Win64-Shipping.exe",
                "GameLauncher.exe",
            ]
        );
        assert!(!found[0].is_store_default);
        assert_eq!(found[0].role, ExecutableRole::ModLoader);
        assert!(!found[1].is_store_default);
        assert_eq!(found[1].role, ExecutableRole::DirectGame);
        assert!(found[2].is_store_default);
        assert_eq!(found[2].role, ExecutableRole::SecondaryLauncher);
    }

    #[test]
    fn scan_classifies_morrowind_direct_editor_and_launcher_and_bypass_precedence() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let launcher = root.join("Morrowind Launcher.exe");
        let direct = root.join("Morrowind.exe");
        let editor = root.join("TES Construction Set.exe");
        std::fs::write(&launcher, b"MZ").unwrap();
        std::fs::write(&direct, b"MZ").unwrap();
        std::fs::write(&editor, b"MZ").unwrap();

        let found =
            scan_game_executables(root, Some(&launcher), InstallPlatform::Windows, "Morrowind");
        assert_eq!(found[0].relative, "Morrowind.exe");
        assert_eq!(found[0].role, ExecutableRole::DirectGame);
        let ed = found
            .iter()
            .find(|c| c.relative == "TES Construction Set.exe")
            .unwrap();
        assert_eq!(ed.role, ExecutableRole::Editor);
        let ln = found
            .iter()
            .find(|c| c.relative == "Morrowind Launcher.exe")
            .unwrap();
        assert_eq!(ln.role, ExecutableRole::SecondaryLauncher);

        // Apply bypass mutates ephemeral settings cleanly and idempotently.
        let mut s = GameSettings {
            bypass_launcher: true,
            ..Default::default()
        };
        let action = LauncherBypassAction::DirectExecutable {
            launcher_relative: "Morrowind Launcher.exe".into(),
            direct_relative: "Morrowind.exe".into(),
            direct_absolute: direct.clone(),
        };
        let note = apply_bypass_to_settings(&mut s, &action);
        assert!(note.contains("Morrowind Launcher.exe -> Morrowind.exe"));
        assert_eq!(s.target_exe, direct.to_string_lossy());

        let mut flag_s = GameSettings {
            bypass_launcher: true,
            launcher_args: "-novid".into(),
            ..Default::default()
        };
        let skip = LauncherBypassAction::SkipFlag {
            launcher_relative: "REDprelauncher.exe".into(),
            flag: "--launcher-skip",
        };
        apply_bypass_to_settings(&mut flag_s, &skip);
        apply_bypass_to_settings(&mut flag_s, &skip);
        assert_eq!(flag_s.launcher_args, "-novid --launcher-skip");
    }
}
