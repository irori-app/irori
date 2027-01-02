//! Fast bounded install-directory anti-cheat scanner for optional Aurelia launches.
//!
//! Covers newly released anti-cheat titles (such as Anti-Cheat Expert games)
//! before they appear in AreWeAntiCheatYet so Aurelia falls back automatically
//! to the official Steam client.

use std::collections::VecDeque;
use std::path::Path;

/// Maximum recursion depth when scanning a game's install directory for
/// bundled anti-cheat markers (covers `<root>/AntiCheatExpert`,
/// `<root>/Game/Binaries/Win64/AntiCheatExpert`, etc.).
const ANTICHEAT_SCAN_MAX_DEPTH: usize = 4;

/// Maximum directories inspected per launch so deeply nested trees stay fast.
const ANTICHEAT_SCAN_MAX_DIRS: usize = 64;

/// Maximum entries read within any single directory so a large sibling asset
/// directory cannot starve BFS from visiting `Binaries/Win64/...`.
const ANTICHEAT_SCAN_MAX_ENTRIES_PER_DIR: usize = 128;

/// Directory names that hold game assets/logs rather than anti-cheat runtimes.
const SKIPPED_ASSET_DIRS: &[&str] = &[
    "paks",
    "textures",
    "audio",
    "sound",
    "music",
    "movies",
    "video",
    "videos",
    "shaders",
    "localization",
    "saved",
    "logs",
];

fn classify_anticheat_entry(name: &str, is_dir: bool) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if is_dir {
        match lower.as_str() {
            "anticheatexpert" => Some("Anti-Cheat Expert"),
            "easyanticheat" | "easyanticheat_eos" => Some("Easy Anti-Cheat"),
            "battleye" => Some("BattlEye"),
            "gameguard" => Some("nProtect GameGuard"),
            "xigncode" => Some("XIGNCODE3"),
            "punkbuster" => Some("PunkBuster"),
            _ => None,
        }
    } else {
        match lower.as_str() {
            "sguard64.exe" | "sguardsvc64.exe" | "ace-base64.dll" | "ace-drv64.sys"
            | "ace-game.sys" => Some("Anti-Cheat Expert"),
            "easyanticheat_eos_setup.exe"
            | "easyanticheat_setup.exe"
            | "start_protected_game.exe" => Some("Easy Anti-Cheat"),
            "beclient_x64.dll" | "beclient.dll" | "beservice_x64.exe" | "beservice.exe" => {
                Some("BattlEye")
            }
            "gamemon.des" | "gamemon64.des" | "npggnt.des" => Some("nProtect GameGuard"),
            "x3.xem" | "xcorona.xem" | "xcorona_x64.xem" => Some("XIGNCODE3"),
            "pbsvc.exe" | "pbcl.dll" => Some("PunkBuster"),
            _ => None,
        }
    }
}

/// Fast, bounded scan of `install_dir` for bundled anti-cheat runtimes so newly
/// released games (such as Anti-Cheat Expert titles not yet in AreWeAntiCheatYet)
/// still fall back automatically to the official Steam client.
pub(crate) fn detect_install_dir_anticheat(install_dir: &Path) -> Option<&'static str> {
    if install_dir.as_os_str().is_empty() || !install_dir.is_dir() {
        return None;
    }
    let mut queue = VecDeque::from([(install_dir.to_path_buf(), 0usize)]);
    let mut dirs_visited = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        dirs_visited += 1;
        if dirs_visited > ANTICHEAT_SCAN_MAX_DIRS {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for (seen, entry) in entries.flatten().enumerate() {
            if seen >= ANTICHEAT_SCAN_MAX_ENTRIES_PER_DIR {
                break;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let is_dir = ft.is_dir();
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if let Some(product) = classify_anticheat_entry(&name_str, is_dir) {
                return Some(product);
            }
            if is_dir
                && depth + 1 < ANTICHEAT_SCAN_MAX_DEPTH
                && !SKIPPED_ASSET_DIRS
                    .iter()
                    .any(|skip| name_str.eq_ignore_ascii_case(skip))
            {
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
    None
}
