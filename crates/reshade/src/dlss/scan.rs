//! Bounded, cancellable local scanner for `nvngx_*.dll` files inside installed
//! game directories.

use std::path::{Path, PathBuf};

use irori_core::cmd_spec::CancellationToken;

use super::{DiscoveredNgxFile, GameNgxSlot, classify_ngx_dll_name, inspect_ngx_dll};
use crate::journal::{DISABLED_SUFFIX, Manifest};

/// Maximum recursion depth below a game's install root. Depth 9 reaches Unreal
/// Engine's `<Game>/Engine/Plugins/Runtime/Nvidia/DLSS/Binaries/ThirdParty/Win64/`
/// without recursing endlessly into user mod trees.
const MAX_SCAN_DEPTH: usize = 9;
/// Maximum directory entries inspected per game folder.
const MAX_SCAN_ENTRIES: usize = 60_000;

/// Heavy asset or non-game folders skipped during NGX DLL discovery.
/// Intentionally keeps `engine`, `plugins`, `binaries`, `bin`, and `streamline`.
const SKIP_SCAN_DIRS: &[&str] = &[
    "content",
    "paks",
    "pak",
    "movies",
    "video",
    "videos",
    "audio",
    "sound",
    "sounds",
    "shaders",
    "reshade-shaders",
    ".git",
    "_commonredist",
    "commonredist",
    "directx",
    "dotnet",
    "vcredist",
    "easyanticheat",
    "battleye",
    "crashreporter",
    "logs",
    "screenshots",
    "saved",
];

fn inside(canonical_root: &Path, path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path)
        .ok()
        .filter(|p| p.starts_with(canonical_root))
}

/// Walk `game_root` with bounded depth and entry count, returning all valid
/// 64-bit PE `nvngx_*.dll` files contained inside `game_root`. Rejects symlinks
/// and respects `cancel`. Blocking.
pub fn scan_game_dir_for_ngx(
    game_root: &Path,
    cancel: &CancellationToken,
) -> Vec<DiscoveredNgxFile> {
    let Ok(canonical_root) = std::fs::canonicalize(game_root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut stack = vec![(canonical_root.clone(), 0usize)];
    let mut seen = 0usize;

    while let Some((dir, depth)) = stack.pop() {
        if cancel.is_cancelled() {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if cancel.is_cancelled() {
                break;
            }
            seen += 1;
            if seen > MAX_SCAN_ENTRIES {
                return found;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            // Never traverse or read symlinks inside game directories.
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            let raw_name = entry.file_name();
            let Some(name_str) = raw_name.to_str() else {
                continue;
            };
            let lower = name_str.to_ascii_lowercase();
            if kind.is_dir() {
                if depth < MAX_SCAN_DEPTH && !SKIP_SCAN_DIRS.contains(&lower.as_str()) {
                    stack.push((path, depth + 1));
                }
            } else if kind.is_file()
                && classify_ngx_dll_name(name_str).is_some()
                && let Some(canon) = inside(&canonical_root, &path)
                && let Ok(rel_path) = canon.strip_prefix(&canonical_root).map(Path::to_path_buf)
                && let Ok(inspected) = inspect_ngx_dll(&canon)
            {
                found.push(DiscoveredNgxFile {
                    path: canon,
                    rel_path,
                    kind: inspected.kind,
                    file_name: inspected.file_name,
                    version: inspected.version,
                    sha256: inspected.sha256,
                    size: inspected.size,
                });
            }
        }
    }

    irori_core::util::sort_by(&mut found, |a, b| {
        a.kind
            .sort_rank()
            .cmp(&b.kind.sort_rank())
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
    found
}

/// Detect all NGX DLL slots inside `game_root`, combining discovered on-disk
/// DLLs with any active or disabled slots tracked in `manifest`. Blocking.
pub fn detect_game_ngx_slots(
    game_root: &Path,
    manifest: Option<&Manifest>,
    cancel: &CancellationToken,
) -> Vec<GameNgxSlot> {
    let discovered = scan_game_dir_for_ngx(game_root, cancel);
    let mut slots: Vec<GameNgxSlot> = Vec::new();

    for file in discovered {
        let backup = manifest.and_then(|m| m.backups.iter().find(|b| b.path == file.rel_path));
        let tracked = manifest.and_then(|m| m.files.iter().find(|f| f.path == file.rel_path));
        let is_swapped = tracked.is_some();
        let enabled = manifest.is_some_and(|m| m.enabled) && is_swapped;
        let (original_version, original_sha256, added_only) = match backup {
            Some(b) => (b.orig_version.clone(), Some(b.orig_sha256.clone()), false),
            None if is_swapped => (None, None, true),
            None => (file.version.clone(), Some(file.sha256.clone()), false),
        };
        slots.push(GameNgxSlot {
            rel_path: file.rel_path,
            kind: file.kind,
            file_name: file.file_name,
            original_version,
            original_sha256,
            active_library_id: tracked.map(|f| f.sha256.clone()),
            added_only,
            enabled,
        });
    }

    // Include any tracked added-only slots currently disabled as `.irori-disabled`
    // (or missing from scan because they were renamed off).
    if let Some(m) = manifest {
        for rec in &m.files {
            if slots.iter().any(|s| s.rel_path == rec.path) {
                continue;
            }
            let Some(raw_name) = rec.path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some((kind, file_name)) = classify_ngx_dll_name(raw_name) else {
                continue;
            };
            let backup = m.backups.iter().find(|b| b.path == rec.path);
            let disabled_path =
                game_root.join(format!("{}{DISABLED_SUFFIX}", rec.path.to_string_lossy()));
            let active_path = game_root.join(&rec.path);
            if !disabled_path.is_file() && !active_path.is_file() {
                continue;
            }
            slots.push(GameNgxSlot {
                rel_path: rec.path.clone(),
                kind,
                file_name,
                original_version: backup.and_then(|b| b.orig_version.clone()),
                original_sha256: backup.map(|b| b.orig_sha256.clone()),
                active_library_id: Some(rec.sha256.clone()),
                added_only: backup.is_none(),
                enabled: m.enabled,
            });
        }
    }

    irori_core::util::sort_by(&mut slots, |a, b| {
        a.kind
            .sort_rank()
            .cmp(&b.kind.sort_rank())
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
    slots
}
