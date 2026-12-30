//! eXoAppleIIGS support: GSplus 1.38 configuration derivation, ROM1/ROM3 path
//! resolution, case-insensitive disk image lookup, and status-line suppression.
//!
//! GSplus 1.38 takes `-cfg <file>` (not `-config`), rewrites its config file in
//! place, and changes into its directory. Every launch writes a fresh derived
//! config inside Irori's launch cache without touching `exo.exo_root`.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core_io::json_store;

use super::conf::exo_host_base;
use super::{ExoEntryMeta, find_file_ci};

/// Maximum `config.txt` size read from disk (1 MiB).
const MAX_IIGS_CONF_BYTES: u64 = 1024 * 1024;
/// Maximum files inspected when auto-discovering Apple IIGS disk images.
const MAX_DISK_SCAN_ENTRIES: usize = 256;

/// Supported Apple IIGS disk image extensions.
const DISK_EXTENSIONS: &[&str] = &["2mg", "po", "hdv", "dsk", "do", "woz", "nib"];

/// Whether `path` has a recognized Apple IIGS disk image extension.
pub fn is_disk_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            let lower = ext.to_ascii_lowercase();
            DISK_EXTENSIONS.iter().any(|known| *known == lower)
        })
}

/// Locate an existing GSplus/GSport `config.txt` in `config_dir` or `game_dir`.
pub fn find_config(config_dir: &Path, game_dir: &Path) -> Option<PathBuf> {
    find_file_ci(config_dir, "config.txt").or_else(|| find_file_ci(game_dir, "config.txt"))
}

/// Locate an Apple IIGS ROM (`ROM1` or `ROM3`) under `eXo/emulators/GSPlus/`.
pub fn find_rom(exo_root: &Path, preferred_name: Option<&str>) -> Option<PathBuf> {
    let emulators = exo_root.join("eXo").join("emulators");
    let dirs = [
        resolve_dir_ci(&emulators, "GSPlus"),
        resolve_dir_ci(&emulators, "GSPort"),
        Some(exo_root.join("eXo").join("util")),
    ];

    let rom_order: Vec<&str> = match preferred_name {
        Some(name) if name.eq_ignore_ascii_case("rom1") => vec!["ROM1", "ROM01", "ROM3", "ROM03"],
        Some(name) if name.eq_ignore_ascii_case("rom3") => vec!["ROM3", "ROM03", "ROM1", "ROM01"],
        Some(name) => vec![name, "ROM3", "ROM1", "ROM03", "ROM01"],
        None => vec!["ROM3", "ROM1", "ROM03", "ROM01"],
    };

    for dir in dirs.into_iter().flatten() {
        for rom in &rom_order {
            if let Some(found) = find_file_ci(&dir, rom) {
                return Some(found);
            }
        }
    }
    None
}

/// Resolve a disk image reference from an eXoAppleIIGS `config.txt`
/// case-insensitively (`game.po` -> `Game.po`, `.2mg`, `.hdv`).
///
/// Cross-folder references (such as `..\OtherGame\disk.2mg`) are resolved
/// within `exo_base` and rejected if they attempt to escape it.
pub fn resolve_disk_image(game_dir: &Path, exo_base: &Path, raw_ref: &str) -> Option<PathBuf> {
    let trimmed = raw_ref.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    let rel = Path::new(&normalized);
    if rel.is_absolute() {
        return rel.is_file().then(|| rel.to_path_buf());
    }

    // Try direct case-insensitive resolution relative to `game_dir`.
    if let Some(resolved) = resolve_path_ci(game_dir, rel)
        && resolved.is_file()
        && stays_within(&resolved, exo_base)
    {
        return Some(resolved);
    }

    // Try resolving by filename directly inside `game_dir` (eXo configs often
    // carry Windows-relative prefixes like `.\Game.po` or `..\foo\Game.po`).
    if let Some(file_name) = rel.file_name().and_then(|n| n.to_str())
        && let Some(found) = find_file_ci(game_dir, file_name)
    {
        return Some(found);
    }

    // Try resolving relative to `exo_base`.
    if let Some(resolved) = resolve_path_ci(exo_base, rel)
        && resolved.is_file()
        && stays_within(&resolved, exo_base)
    {
        return Some(resolved);
    }

    None
}

/// Discover Apple IIGS disk images inside `game_dir`, sorted deterministically.
pub fn discover_disk_images(game_dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(game_dir) else {
        return Vec::new();
    };
    let mut disks: Vec<PathBuf> = read
        .flatten()
        .take(MAX_DISK_SCAN_ENTRIES)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| is_disk_image(p))
        .collect();
    disks.sort();
    disks
}

/// Prepare a fresh GSplus 1.38 config under `launch_dir` for `exo` and return
/// its path (to pass to GSplus via `-cfg <file>`).
pub fn prepare_gsplus_config(
    exo: &ExoEntryMeta,
    launch_dir: &Path,
    app_name: &str,
) -> Result<PathBuf> {
    let exo_base = exo_host_base(exo);
    let raw = match find_config(&exo.config_dir, &exo.game_dir) {
        Some(path) => Some(read_bounded(&path)?),
        None => None,
    };

    let translated = match raw.as_deref() {
        Some(text) => translate_gsplus_config(text, &exo.game_dir, &exo_base, &exo.exo_root),
        None => synthesize_gsplus_config(&exo.game_dir, &exo.exo_root)?,
    };

    let safe_name = irori_core::paths::sanitize(app_name);
    let run_dir = launch_dir.join(format!("iigs-{safe_name}"));
    let out_path = run_dir.join("config.txt");
    json_store::write_bytes(&out_path, translated.as_bytes())
        .with_context(|| format!("writing GSplus config {}", out_path.display()))?;
    Ok(out_path)
}

/// Translate an eXoAppleIIGS `config.txt` for GSplus 1.38:
/// - resolves `s5d*`/`s6d*`/`s7d*` disk paths case-insensitively and omits missing disks;
/// - points `g_cfg_rom_path` at `eXo/emulators/GSPlus/ROM1` or `ROM3`;
/// - sets `g_status_enable = 0` so GSplus 1.38 hides its debug status lines.
pub fn translate_gsplus_config(
    raw: &str,
    game_dir: &Path,
    exo_base: &Path,
    exo_root: &Path,
) -> String {
    let mut out = String::with_capacity(raw.len() + 256);
    let mut saw_rom = false;
    let mut saw_status = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let key = k.trim();
        let key_lower = key.to_ascii_lowercase();
        let val = v.trim();

        if key_lower == "g_status_enable" {
            out.push_str("g_status_enable = 0\n");
            saw_status = true;
            continue;
        }

        if key_lower == "g_cfg_rom_path" {
            saw_rom = true;
            let preferred = Path::new(&val.replace('\\', "/"))
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string);
            if let Some(rom) = find_rom(exo_root, preferred.as_deref()) {
                out.push_str(&format!("g_cfg_rom_path = {}\n", format_path(&rom)));
            } else {
                out.push_str(line);
                out.push('\n');
            }
            continue;
        }

        if is_slot_drive_key(&key_lower) {
            if val.is_empty() {
                continue;
            }
            if let Some(disk) = resolve_disk_image(game_dir, exo_base, val) {
                out.push_str(&format!("{key} = {}\n", format_path(&disk)));
            }
            // Six eXo configs reference a disk that never shipped; omit missing
            // slots cleanly so GSplus boots without stalling.
            continue;
        }

        out.push_str(line);
        out.push('\n');
    }

    if !saw_rom && let Some(rom) = find_rom(exo_root, None) {
        out.push_str(&format!("g_cfg_rom_path = {}\n", format_path(&rom)));
    }
    if !saw_status {
        out.push_str("g_status_enable = 0\n");
    }
    out
}

/// Synthesize a GSplus 1.38 config for an eXoAppleIIGS game without `config.txt`
/// (for example titles originally configured for MAME on Windows).
pub fn synthesize_gsplus_config(game_dir: &Path, exo_root: &Path) -> Result<String> {
    let disks = discover_disk_images(game_dir);
    if disks.is_empty() {
        bail!(
            "No Apple IIGS disk images (.2mg, .po, .hdv) were found in {}",
            game_dir.display()
        );
    }

    let mut out = String::new();
    if let Some(rom) = find_rom(exo_root, Some("ROM3")) {
        out.push_str(&format!("g_cfg_rom_path = {}\n", format_path(&rom)));
    }
    out.push_str("g_status_enable = 0\n");

    let mut s7_slot = 1usize;
    let mut s5_slot = 1usize;
    for disk in disks {
        let ext = disk
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let size = std::fs::metadata(&disk).map_or(0, |m| m.len());
        let is_hdd = ext == "hdv" || size > 900 * 1024;
        if is_hdd && s7_slot <= 8 {
            out.push_str(&format!("s7d{s7_slot} = {}\n", format_path(&disk)));
            s7_slot += 1;
        } else if s5_slot <= 2 {
            out.push_str(&format!("s5d{s5_slot} = {}\n", format_path(&disk)));
            s5_slot += 1;
        } else if s7_slot <= 8 {
            out.push_str(&format!("s7d{s7_slot} = {}\n", format_path(&disk)));
            s7_slot += 1;
        }
    }
    Ok(out)
}

fn is_slot_drive_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() == 4
        && bytes[0] == b's'
        && matches!(bytes[1], b'5' | b'6' | b'7')
        && bytes[2] == b'd'
        && bytes[3].is_ascii_digit()
        && bytes[3] != b'0'
}

fn format_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn resolve_dir_ci(parent: &Path, name: &str) -> Option<PathBuf> {
    let exact = parent.join(name);
    if exact.is_dir() {
        return Some(exact);
    }
    let read = std::fs::read_dir(parent).ok()?;
    for entry in read.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir())
            && entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name)
        {
            return Some(entry.path());
        }
    }
    None
}

fn resolve_path_ci(base: &Path, rel: &Path) -> Option<PathBuf> {
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                cur.pop();
            }
            Component::Normal(name) => {
                let want = name.to_string_lossy();
                // Read the directory listing even on case-insensitive filesystems so
                // the exact on-disk casing (`Game.po` vs `game.po`) is preserved.
                let mut matches: Vec<_> = std::fs::read_dir(&cur)
                    .ok()?
                    .flatten()
                    .map(|e| e.file_name())
                    .filter(|n| n.to_string_lossy().eq_ignore_ascii_case(&want))
                    .collect();
                matches.sort();
                let picked = matches.into_iter().next()?;
                cur.push(picked);
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(cur)
}

fn stays_within(candidate: &Path, root: &Path) -> bool {
    let Ok(cand_canon) = std::fs::canonicalize(candidate) else {
        return false;
    };
    let Ok(root_canon) = std::fs::canonicalize(root) else {
        return false;
    };
    cand_canon.starts_with(&root_canon)
}

fn read_bounded(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path)
        .with_context(|| format!("reading metadata of {}", path.display()))?;
    if meta.len() > MAX_IIGS_CONF_BYTES {
        bail!("{} exceeds the 1 MiB config size limit", path.display());
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
