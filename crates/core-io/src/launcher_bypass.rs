//! Secondary pre-launcher detection, direct-game executable bypass resolution,
//! and alternate executable role classification (mod loaders, map editors,
//! secondary launchers).
//!
//! Blocking filesystem walks (`resolve_launcher_bypass`) must run off the UI
//! thread.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use irori_core::InstallPlatform;

const MAX_SCAN_DEPTH: usize = 3;
const MAX_VISITED_ENTRIES: usize = 2_000;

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

const MOD_LOADER_SUBSTRINGS: &[&str] = &[
    "skse",
    "f4se",
    "nvse",
    "obse",
    "sfse",
    "fose",
    "mwse",
    "smapi",
    "smokeloader",
    "openmw",
    "openjk",
    "bepinex",
    "melonloader",
    "wse2",
    "plugy",
    "d2se",
    "modloader",
    "modorganizer",
    "r2modman",
];

const EDITOR_SUBSTRINGS: &[&str] = &[
    "creationkit",
    "construction set",
    "constructionset",
    "geck",
    "worldedit",
    "mapeditor",
    "map_editor",
    "map editor",
    "leveleditor",
    "level_editor",
    "level editor",
    "hammer",
    "toolset",
    "radiant",
    "unrealed",
    "editor",
    "sdk",
];

const GENERIC_LAUNCHER_SUFFIXES: &[&str] =
    &["prelauncher", "launcher", "launchpad", "autorun", "starter"];

struct KnownLauncherRule {
    /// Lowercased relative paths or bare filenames of the secondary launcher.
    launchers: &'static [&'static str],
    /// Ordered direct game executable relative paths or bare filenames.
    direct_targets: &'static [&'static str],
    /// Optional fallback CLI flag when only the launcher exists on disk.
    skip_flag: Option<&'static str>,
}

const KNOWN_LAUNCHERS: &[KnownLauncherRule] = &[
    // Bethesda (Gamebryo / Creation Engine)
    KnownLauncherRule {
        launchers: &["morrowind launcher.exe"],
        direct_targets: &["morrowind.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["oblivionlauncher.exe"],
        direct_targets: &["oblivion.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["falloutnvlauncher.exe"],
        direct_targets: &["falloutnv.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["falloutlauncher.exe", "falloutlaunchersteam.exe"],
        direct_targets: &["fallout3.exe", "falloutnv.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["skyrimselauncher.exe"],
        direct_targets: &["skyrimse.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["skyrimlauncher.exe"],
        direct_targets: &["tesv.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["fallout4launcher.exe"],
        direct_targets: &["fallout4.exe"],
        skip_flag: None,
    },
    // CD Projekt RED (REDlauncher)
    KnownLauncherRule {
        launchers: &["redprelauncher.exe"],
        direct_targets: &[
            "bin/x64/cyberpunk2077.exe",
            "bin/x64_dx12/witcher3.exe",
            "bin/x64/witcher3.exe",
        ],
        skip_flag: Some("--launcher-skip"),
    },
    // Larian Studios (LariLauncher)
    KnownLauncherRule {
        launchers: &["launcher/larilauncher.exe", "larilauncher.exe"],
        direct_targets: &[
            "bin/bg3_dx11.exe",
            "bin/bg3.exe",
            "defed/bin/eocapp.exe",
            "bin/eocapp.exe",
        ],
        skip_flag: Some("--skip-launcher"),
    },
    // BioWare / Classic RPGs / Piranha Bytes
    KnownLauncherRule {
        launchers: &["nwlauncher.exe", "nwn.exe"],
        direct_targets: &["nwmain.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["daoriginslauncher.exe"],
        direct_targets: &["bin_ship/daorigins.exe", "daorigins.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["masseffectlauncher.exe"],
        direct_targets: &["binaries/masseffect.exe", "masseffect.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["masseffect2launcher.exe"],
        direct_targets: &["binaries/masseffect2.exe", "masseffect2.exe"],
        skip_flag: None,
    },
    KnownLauncherRule {
        launchers: &["gothicstarter.exe"],
        direct_targets: &[
            "system/gothic2.exe",
            "system/gothic.exe",
            "gothic2.exe",
            "gothic.exe",
        ],
        skip_flag: None,
    },
    // Paradox launcher (`dowser.exe`) — direct target varies per title.
    KnownLauncherRule {
        launchers: &["dowser.exe", "launcher/dowser.exe"],
        direct_targets: &[
            "stellaris.exe",
            "eu4.exe",
            "hoi4.exe",
            "binaries/ck3.exe",
            "ck3.exe",
            "binaries/victoria3.exe",
            "victoria3.exe",
            "binaries/imperator.exe",
        ],
        skip_flag: None,
    },
];

/// High-level role of an executable discovered in a game's install folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExecutableRole {
    /// Direct game binary paired with a detected secondary launcher.
    DirectGame,
    /// Script extender or mod loader executable (`skse64_loader.exe`, `openmw.exe`, …).
    ModLoader,
    /// Map, level, world, or mod editor (`TES Construction Set.exe`, `CreationKit.exe`, …).
    Editor,
    /// Secondary pre-launch window (`SkyrimSELauncher.exe`, `Morrowind Launcher.exe`, …).
    SecondaryLauncher,
    #[default]
    Other,
}

/// Action taken at launch time when `iroriBypassLauncher` is enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherBypassAction {
    /// Launch a direct game binary instead of the secondary launcher executable.
    DirectExecutable {
        launcher_relative: String,
        direct_relative: String,
        direct_absolute: PathBuf,
    },
    /// Append a known skip-launcher CLI flag to the store executable.
    SkipFlag {
        launcher_relative: String,
        flag: &'static str,
    },
}

/// Classify a discovered executable relative path into a UI-friendly role.
pub fn classify_executable_role(relative: &str, is_bypass_target: bool) -> ExecutableRole {
    if is_bypass_target {
        return ExecutableRole::DirectGame;
    }
    let lower = relative.to_ascii_lowercase();
    let filename = lower.rsplit('/').next().unwrap_or(&lower);
    if MOD_LOADER_SUBSTRINGS.iter().any(|k| filename.contains(k)) {
        return ExecutableRole::ModLoader;
    }
    if is_known_launcher_path(&lower, filename) || is_generic_launcher_filename(filename) {
        return ExecutableRole::SecondaryLauncher;
    }
    if EDITOR_SUBSTRINGS.iter().any(|k| filename.contains(k)) {
        return ExecutableRole::Editor;
    }
    ExecutableRole::Other
}

/// Append `flag` to `launcher_args` idempotently (no duplicate token).
pub fn append_skip_flag(launcher_args: &str, flag: &str) -> String {
    let trimmed = launcher_args.trim();
    if trimmed.is_empty() {
        return flag.to_string();
    }
    let tokens = irori_core::cmd_spec::split_args(trimmed);
    if tokens.iter().any(|tok| tok.eq_ignore_ascii_case(flag)) {
        return trimmed.to_string();
    }
    format!("{trimmed} {flag}")
}

/// Resolve a secondary launcher bypass from an already-scanned list of
/// `(absolute, forward_slash_relative)` candidates inside `install_dir`.
pub fn resolve_launcher_bypass_from_candidates(
    install_dir: &Path,
    store_exe: Option<&Path>,
    candidates: &[(PathBuf, String)],
    game_title: &str,
) -> Option<LauncherBypassAction> {
    let valid: Vec<(&PathBuf, &str)> = candidates
        .iter()
        .filter(|(abs, rel)| !rel.is_empty() && abs.starts_with(install_dir))
        .map(|(abs, rel)| (abs, rel.as_str()))
        .collect();
    if valid.is_empty() {
        return None;
    }

    let store_rel = store_exe.and_then(|exe| relative_in_dir(install_dir, exe));
    if let Some(ref rel) = store_rel {
        return resolve_for_known_store_exe(install_dir, rel, &valid, game_title);
    }

    // Store executable unknown (e.g. GOG/Amazon before reading manifest):
    // match ONLY explicit known launcher pairs to prevent false positives.
    for rule in KNOWN_LAUNCHERS {
        let Some((_, launcher_rel)) = valid
            .iter()
            .find(|(_, rel)| matches_rule_pattern(rel, rule.launchers))
        else {
            continue;
        };
        if let Some((abs, direct_rel)) =
            find_direct_target(&valid, rule.direct_targets, launcher_rel)
        {
            return Some(LauncherBypassAction::DirectExecutable {
                launcher_relative: (*launcher_rel).to_string(),
                direct_relative: direct_rel.to_string(),
                direct_absolute: abs.clone(),
            });
        }
        if let Some(flag) = rule.skip_flag {
            return Some(LauncherBypassAction::SkipFlag {
                launcher_relative: (*launcher_rel).to_string(),
                flag,
            });
        }
    }
    None
}

/// Scan `install_dir` (bounded BFS, depth <= 3, skipping symlinks) and resolve
/// a secondary launcher bypass for launch time or launch preview.
pub fn resolve_launcher_bypass(
    install_dir: &Path,
    store_exe: Option<&Path>,
    platform: InstallPlatform,
    game_title: &str,
) -> Option<LauncherBypassAction> {
    if !install_dir.is_dir() || platform == InstallPlatform::Browser {
        return None;
    }
    let candidates = scan_candidates_bounded(install_dir, store_exe, platform);
    resolve_launcher_bypass_from_candidates(install_dir, store_exe, &candidates, game_title)
}

fn resolve_for_known_store_exe(
    install_dir: &Path,
    store_rel: &str,
    valid: &[(&PathBuf, &str)],
    game_title: &str,
) -> Option<LauncherBypassAction> {
    let store_lower = store_rel.to_ascii_lowercase();
    let store_file = store_lower.rsplit('/').next().unwrap_or(&store_lower);

    // 1. Explicit known secondary-launcher rule.
    if let Some(rule) = KNOWN_LAUNCHERS
        .iter()
        .find(|r| matches_rule_pattern(&store_lower, r.launchers))
    {
        if let Some((abs, direct_rel)) = find_direct_target(valid, rule.direct_targets, store_rel) {
            return Some(LauncherBypassAction::DirectExecutable {
                launcher_relative: store_rel.to_string(),
                direct_relative: direct_rel.to_string(),
                direct_absolute: abs.clone(),
            });
        }
        if let Some(flag) = rule.skip_flag {
            return Some(LauncherBypassAction::SkipFlag {
                launcher_relative: store_rel.to_string(),
                flag,
            });
        }
    } else if !is_generic_launcher_for_title(store_file, game_title) {
        // Store executable does not look like a secondary launcher: never redirect.
        return None;
    }

    // 2. Generic heuristic for secondary launchers not in the explicit table.
    let pool: Vec<(&PathBuf, &str)> = valid
        .iter()
        .copied()
        .filter(|(_, rel)| {
            !rel.eq_ignore_ascii_case(store_rel)
                && matches!(classify_executable_role(rel, false), ExecutableRole::Other)
        })
        .collect();
    if pool.is_empty() {
        return None;
    }

    let store_dir = parent_rel(store_rel);
    let stripped = strip_launcher_suffix(store_file);

    // 2a. Exact match on stripped stem (e.g. `FooLauncher.exe` -> `Foo.exe`).
    if !stripped.is_empty() {
        let stripped_sq = squash(&stripped);
        let mut stem_matches: Vec<(&PathBuf, &str)> = pool
            .iter()
            .copied()
            .filter(|(_, rel)| {
                let s = squash(&file_stem_lower(rel));
                s == stripped_sq
                    || (stripped_sq.len() >= 3
                        && rel.to_ascii_lowercase().ends_with("-shipping.exe")
                        && s.starts_with(&stripped_sq))
            })
            .collect();
        if !stem_matches.is_empty() {
            stem_matches.sort_by_key(|(_, rel)| preference_key(rel, store_dir));
            if let Some(&(abs, rel)) = stem_matches.first() {
                return Some(LauncherBypassAction::DirectExecutable {
                    launcher_relative: store_rel.to_string(),
                    direct_relative: rel.to_string(),
                    direct_absolute: abs.clone(),
                });
            }
        }
    }

    // 2b. Unique Unreal `*-Shipping.exe` binary.
    let shipping: Vec<(&PathBuf, &str)> = pool
        .iter()
        .copied()
        .filter(|(_, rel)| rel.to_ascii_lowercase().ends_with("-shipping.exe"))
        .collect();
    if shipping.len() == 1
        && let Some(&(abs, rel)) = shipping.first()
    {
        return Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: store_rel.to_string(),
            direct_relative: rel.to_string(),
            direct_absolute: abs.clone(),
        });
    }

    // 2c. Unique match against squashed game title or install folder name.
    let title_sq = squash(game_title);
    let folder_sq = install_dir
        .file_name()
        .map(|n| squash(&n.to_string_lossy()))
        .unwrap_or_default();
    let named: Vec<(&PathBuf, &str)> = pool
        .iter()
        .copied()
        .filter(|(_, rel)| {
            let s = squash(&file_stem_lower(rel));
            !s.is_empty() && (s == title_sq || s == folder_sq)
        })
        .collect();
    if named.len() == 1
        && let Some(&(abs, rel)) = named.first()
    {
        return Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: store_rel.to_string(),
            direct_relative: rel.to_string(),
            direct_absolute: abs.clone(),
        });
    }

    // 2d. Single non-tool executable in the same folder or install root.
    let same_dir: Vec<(&PathBuf, &str)> = pool
        .iter()
        .copied()
        .filter(|(_, rel)| parent_rel(rel).eq_ignore_ascii_case(store_dir))
        .collect();
    if same_dir.len() == 1
        && let Some(&(abs, rel)) = same_dir.first()
    {
        return Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: store_rel.to_string(),
            direct_relative: rel.to_string(),
            direct_absolute: abs.clone(),
        });
    }
    if !store_dir.is_empty() {
        let root_only: Vec<(&PathBuf, &str)> = pool
            .iter()
            .copied()
            .filter(|(_, rel)| !rel.contains('/'))
            .collect();
        if root_only.len() == 1
            && let Some(&(abs, rel)) = root_only.first()
        {
            return Some(LauncherBypassAction::DirectExecutable {
                launcher_relative: store_rel.to_string(),
                direct_relative: rel.to_string(),
                direct_absolute: abs.clone(),
            });
        }
    }

    None
}

fn find_direct_target<'a>(
    valid: &[(&'a PathBuf, &'a str)],
    targets: &[&str],
    launcher_rel: &str,
) -> Option<(&'a PathBuf, &'a str)> {
    for target in targets {
        let exact = valid.iter().copied().find(|(_, rel)| {
            !rel.eq_ignore_ascii_case(launcher_rel) && rel.eq_ignore_ascii_case(target)
        });
        if exact.is_some() {
            return exact;
        }
        if !target.contains('/') {
            let by_name = valid.iter().copied().find(|(_, rel)| {
                !rel.eq_ignore_ascii_case(launcher_rel)
                    && rel
                        .rsplit('/')
                        .next()
                        .is_some_and(|f| f.eq_ignore_ascii_case(target))
            });
            if by_name.is_some() {
                return by_name;
            }
        }
    }
    None
}

fn matches_rule_pattern(rel: &str, patterns: &[&str]) -> bool {
    let lower = rel.to_ascii_lowercase();
    let filename = lower.rsplit('/').next().unwrap_or(&lower);
    patterns.iter().any(|p| {
        if p.contains('/') {
            lower == *p
        } else {
            filename == *p
        }
    })
}

fn is_known_launcher_path(lower_rel: &str, lower_filename: &str) -> bool {
    KNOWN_LAUNCHERS.iter().any(|rule| {
        rule.launchers.iter().any(|p| {
            if p.contains('/') {
                lower_rel == *p
            } else {
                lower_filename == *p
            }
        })
    })
}

fn is_generic_launcher_filename(lower_filename: &str) -> bool {
    let stem = file_stem_lower(lower_filename);
    let sq = squash(&stem);
    if sq.is_empty() {
        return false;
    }
    GENERIC_LAUNCHER_SUFFIXES
        .iter()
        .any(|suffix| sq == *suffix || sq.ends_with(suffix))
}

fn is_generic_launcher_for_title(lower_filename: &str, game_title: &str) -> bool {
    let stem = file_stem_lower(lower_filename);
    let sq = squash(&stem);
    if sq.is_empty() {
        return false;
    }
    let title_sq = squash(game_title);
    GENERIC_LAUNCHER_SUFFIXES
        .iter()
        .any(|suffix| (sq == *suffix || sq.ends_with(suffix)) && !title_sq.contains(suffix))
}

fn strip_launcher_suffix(lower_filename: &str) -> String {
    let stem = file_stem_lower(lower_filename);
    let mut trimmed = stem.trim().to_string();
    for suffix in GENERIC_LAUNCHER_SUFFIXES {
        if let Some(prefix) = trimmed.strip_suffix(suffix) {
            trimmed = prefix.trim_end_matches([' ', '_', '-', '.']).to_string();
            break;
        }
    }
    trimmed
}

fn file_stem_lower(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
    for ext in [".x86_64", ".x86", ".exe", ".sh", ".app", ".appimage"] {
        if let Some(stripped) = name.strip_suffix(ext) {
            return stripped.to_string();
        }
    }
    name
}

fn parent_rel(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn preference_key(rel: &str, store_dir: &str) -> (u8, usize, String) {
    let same_dir = u8::from(!parent_rel(rel).eq_ignore_ascii_case(store_dir));
    let depth = rel.bytes().filter(|&b| b == b'/').count();
    (same_dir, depth, rel.to_ascii_lowercase())
}

fn relative_in_dir(install_dir: &Path, path: &Path) -> Option<String> {
    if let Ok(rel) = path.strip_prefix(install_dir) {
        let s = forward_slash_rel(rel);
        return (!s.is_empty()).then_some(s);
    }
    if let (Ok(canon_dir), Ok(canon_exe)) = (
        std::fs::canonicalize(install_dir),
        std::fs::canonicalize(path),
    ) && let Ok(rel) = canon_exe.strip_prefix(&canon_dir)
    {
        let s = forward_slash_rel(rel);
        return (!s.is_empty()).then_some(s);
    }
    None
}

fn forward_slash_rel(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn scan_candidates_bounded(
    install_dir: &Path,
    store_exe: Option<&Path>,
    platform: InstallPlatform,
) -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if let Some(exe) = store_exe
        && exe.exists()
        && let Some(rel) = relative_in_dir(install_dir, exe)
        && seen.insert(rel.to_ascii_lowercase())
    {
        out.push((exe.to_path_buf(), rel));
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
                        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
                    && let Ok(rel) = path.strip_prefix(install_dir)
                {
                    let rel_str = forward_slash_rel(rel);
                    if !rel_str.is_empty() && seen.insert(rel_str.to_ascii_lowercase()) {
                        out.push((path, rel_str));
                    }
                    continue;
                }
                if depth < MAX_SCAN_DEPTH && !is_ignored_dir(&path) {
                    queue.push_back((path, depth + 1));
                }
                continue;
            }
            if ft.is_file()
                && is_candidate_file(&path, platform)
                && let Ok(rel) = path.strip_prefix(install_dir)
            {
                let rel_str = forward_slash_rel(rel);
                if !rel_str.is_empty() && seen.insert(rel_str.to_ascii_lowercase()) {
                    out.push((path, rel_str));
                }
            }
        }
        if visited > MAX_VISITED_ENTRIES {
            break;
        }
    }
    out
}

fn is_ignored_dir(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    IGNORED_DIRS.iter().any(|ignored| name == *ignored)
}

fn is_candidate_file(path: &Path, platform: InstallPlatform) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.is_empty() || IGNORED_NAME_SUBSTRINGS.iter().any(|w| name.contains(w)) {
        return false;
    }
    match platform {
        InstallPlatform::Windows => name.ends_with(".exe"),
        InstallPlatform::Mac => {
            name.ends_with(".sh")
                || (cfg!(unix) && irori_core::util::is_executable(path) && !has_non_exec_ext(&name))
        }
        InstallPlatform::Linux => {
            name.ends_with(".sh")
                || name.ends_with(".x86_64")
                || name.ends_with(".x86")
                || name.ends_with(".appimage")
                || (cfg!(unix) && irori_core::util::is_executable(path) && !has_non_exec_ext(&name))
        }
        InstallPlatform::Browser => false,
    }
}

fn has_non_exec_ext(lower_name: &str) -> bool {
    lower_name.contains(".so")
        || [
            ".dll", ".exe", ".txt", ".cfg", ".ini", ".json", ".xml", ".pak", ".log", ".md", ".png",
            ".jpg", ".svg", ".pdf",
        ]
        .iter()
        .any(|ext| lower_name.ends_with(ext))
}

#[cfg(test)]
#[path = "launcher_bypass_tests.rs"]
mod tests;
