//! Multi-disk ROM folder auto-discovery and single-pass catalog ROM indexing.
//!
//! Scans the user's home directory and mounted drives (Linux `/run/media`,
//! `/media`, `/mnt`; macOS `/Volumes`; Windows `D:\`..`Z:\`) for standard ROM
//! roots (`Emulation/roms`, `retrodeck/roms`, `Games/ROMs`, `ROMs`), ignoring
//! empty scaffold folders containing only frontend notes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::paths;
use irori_settings_schema::AppSettings;

use crate::byod::{has_game_dump_marker, match_tokens, origin_extensions, origin_hints};
use crate::copy_match::{DetectedCopy, DetectedSource};

const MAX_MOUNTS: usize = 32;
const MAX_PROBE_ENTRIES: usize = 512;
const MAX_SCAN_DEPTH: usize = 5;
const MAX_INDEX_FILES_PER_ROOT: usize = 4096;

const REL_LAYOUTS: &[&[&str]] = &[
    &["Emulation", "roms"],
    &["retrodeck", "roms"],
    &["Games", "ROMs"],
    &["Games", "roms"],
    &["Games", "Roms"],
    &["games", "ROMs"],
    &["games", "roms"],
    &["games", "Roms"],
    &["ROMs"],
    &["roms"],
    &["Roms"],
];

const NOTE_EXTS: &[&str] = &[
    "txt", "md", "xml", "json", "ini", "cfg", "nfo", "png", "jpg", "jpeg", "webp", "gif", "pdf",
    "html", "db", "sh", "bat",
];

fn candidate_layouts(base: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    REL_LAYOUTS.iter().map(move |parts| {
        parts
            .iter()
            .fold(base.to_path_buf(), |acc, part| acc.join(part))
    })
}

fn dir_children(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .take(MAX_MOUNTS)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

/// Top-level mount points of secondary and removable drives on the current OS.
pub fn mount_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        for letter in b'D'..=b'Z' {
            let drive = PathBuf::from(format!("{}:\\", letter as char));
            if drive.is_dir() {
                out.push(drive);
            }
        }
    } else if cfg!(target_os = "macos") {
        out.extend(dir_children(Path::new("/Volumes")));
    } else {
        for parent in ["/run/media", "/media"] {
            for child in dir_children(Path::new(parent)) {
                out.extend(dir_children(&child));
                out.push(child);
            }
        }
        out.extend(dir_children(Path::new("/mnt")));
    }
    out
}

#[cfg(unix)]
fn dir_identity(path: &Path) -> String {
    use std::os::unix::fs::MetadataExt as _;
    match std::fs::metadata(path) {
        Ok(m) => format!("{}:{}", m.dev(), m.ino()),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(not(unix))]
fn dir_identity(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
        .to_lowercase()
}

fn is_ignored_note(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with('.')
        || lower
            .rsplit_once('.')
            .is_some_and(|(_, ext)| NOTE_EXTS.contains(&ext))
}

/// True when `root` holds at least one non-note file or game dump folder within
/// two levels, so empty EmuDeck/RetroDECK scaffold trees are skipped.
fn root_has_content(root: &Path) -> bool {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut visited = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_PROBE_ENTRIES {
                return false;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                let p = entry.path();
                if has_game_dump_marker(&p) {
                    return true;
                }
                if depth < 2 {
                    stack.push((p, depth + 1));
                }
            } else if kind.is_file() && !is_ignored_note(&name) {
                return true;
            }
        }
    }
    false
}

/// Discover non-empty ROM folders under `home` and the mounted drive roots `mounts`.
pub fn discover_rom_roots_under(home: &Path, mounts: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    std::iter::once(home)
        .chain(mounts.iter().map(PathBuf::as_path))
        .filter(|base| base.is_dir())
        .flat_map(candidate_layouts)
        .filter(|cand| cand.is_dir() && seen.insert(dir_identity(cand)) && root_has_content(cand))
        .collect()
}

/// Discover non-empty ROM folders across the user's home directory and mounted drives.
pub fn discover_rom_roots() -> Vec<PathBuf> {
    discover_rom_roots_under(&paths::expand_home("~"), &mount_roots())
}

/// Filter `discovered` down to folders not already covered by `app.rom_folders`
/// or `app.recomp_sources`.
pub fn unlinked_discovered_roots_from(app: &AppSettings, discovered: &[PathBuf]) -> Vec<PathBuf> {
    let existing: Vec<PathBuf> = app
        .rom_folders
        .iter()
        .chain(&app.recomp_sources)
        .map(|raw| paths::expand_home(raw.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    let existing_ids: HashSet<String> = existing.iter().map(|p| dir_identity(p)).collect();
    discovered
        .iter()
        .filter(|cand| {
            !existing_ids.contains(&dir_identity(cand))
                && !existing
                    .iter()
                    .any(|e| cand.starts_with(e) || e.starts_with(cand))
        })
        .cloned()
        .collect()
}

/// Discover multi-disk ROM folders that are not yet configured in settings.
pub fn unlinked_discovered_roots(app: &AppSettings) -> Vec<PathBuf> {
    unlinked_discovered_roots_from(app, &discover_rom_roots())
}

#[derive(Debug, Clone)]
struct IndexedEntry {
    path: PathBuf,
    tokens: Vec<String>,
    ext: String,
    dir_lower: Arc<str>,
    is_dump_dir: bool,
}

/// In-memory index built in a single bounded filesystem pass across configured
/// and auto-discovered ROM folders so catalog matching never repeats disk walks.
#[derive(Debug, Default)]
pub struct RomIndex {
    entries: Vec<IndexedEntry>,
    /// Inverted token -> sorted entry indices map so `find_match` inspects only
    /// entries sharing at least one token with the query.
    by_token: HashMap<String, Vec<usize>>,
}

impl RomIndex {
    /// Walk configured `recomp_sources`, `rom_folders`, and `extra_roots` once.
    pub fn scan(app: &AppSettings, extra_roots: &[PathBuf]) -> Self {
        let mut seen_ids = HashSet::new();
        let roots = app
            .recomp_sources
            .iter()
            .chain(&app.rom_folders)
            .map(|raw| paths::expand_home(raw.trim()))
            .chain(extra_roots.iter().cloned())
            .filter(|p| p.is_dir() && seen_ids.insert(dir_identity(p)));
        let mut entries = Vec::new();
        for root in roots {
            let mut visited = 0usize;
            walk_index(&root, 0, &mut visited, &mut entries);
        }
        let mut by_token: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, item) in entries.iter().enumerate() {
            for tok in &item.tokens {
                let list = by_token.entry(tok.clone()).or_default();
                if list.last().copied() != Some(idx) {
                    list.push(idx);
                }
            }
        }
        Self { entries, by_token }
    }

    /// True if at least one indexed ROM, ISO, or dump directory matches `(origin, title)`.
    pub fn has_match(&self, origin: Option<&str>, title: &str) -> bool {
        self.find_match(origin, title).is_some()
    }

    /// Find the best matching local ROM, ISO, or dump directory for `(origin, title)`.
    pub fn find_match(&self, origin: Option<&str>, title: &str) -> Option<DetectedCopy> {
        if self.entries.is_empty() {
            return None;
        }
        let target = match_tokens(title);
        if target.is_empty() {
            return None;
        }
        let mut cand_indices: Vec<usize> = Vec::new();
        for tok in &target {
            if let Some(postings) = self.by_token.get(tok) {
                cand_indices.extend_from_slice(postings);
            }
        }
        if cand_indices.is_empty() {
            return None;
        }
        cand_indices.sort_unstable();
        cand_indices.dedup();

        let hints = origin.map(origin_hints).unwrap_or(&[]);
        let exts = origin.map(origin_extensions).unwrap_or(&[]);

        let mut best: Option<(bool, &IndexedEntry)> = None;
        for idx in cand_indices {
            let Some(item) = self.entries.get(idx) else {
                continue;
            };
            let in_console_dir =
                hints.is_empty() || hints.iter().any(|h| item.dir_lower.contains(h));
            let overlap = target.iter().filter(|t| item.tokens.contains(t)).count();
            if overlap == 0 {
                continue;
            }
            let all_match = overlap == target.len();
            let matched = if item.is_dump_dir {
                all_match && in_console_dir
            } else {
                let ext_ok = exts.is_empty() || exts.contains(&item.ext.as_str());
                ext_ok && (all_match || (overlap * 2 >= target.len() && in_console_dir))
            };
            if !matched {
                continue;
            }
            let exact = all_match && in_console_dir;
            if exact {
                best = Some((true, item));
                break;
            }
            if best.is_none() {
                best = Some((false, item));
            }
        }

        let (_, item) = best?;
        let source = if item.is_dump_dir {
            DetectedSource::RomDump
        } else {
            DetectedSource::RomFile(item.ext.to_ascii_uppercase())
        };
        Some(DetectedCopy {
            source,
            path: item.path.clone(),
        })
    }
}

fn walk_index(dir: &Path, depth: usize, visited: &mut usize, out: &mut Vec<IndexedEntry>) {
    if depth > MAX_SCAN_DEPTH || *visited >= MAX_INDEX_FILES_PER_ROOT {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let dir_lower: Arc<str> = Arc::from(dir.to_string_lossy().to_ascii_lowercase());

    for entry in read.flatten() {
        if *visited >= MAX_INDEX_FILES_PER_ROOT {
            return;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        *visited += 1;

        if meta.is_file() {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if ext.is_empty() || is_ignored_note(&fname) {
                continue;
            }
            let stem = Path::new(&fname)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(fname);
            let tokens = match_tokens(&stem);
            if !tokens.is_empty() {
                out.push(IndexedEntry {
                    path,
                    tokens,
                    ext,
                    dir_lower: Arc::clone(&dir_lower),
                    is_dump_dir: false,
                });
            }
        } else if meta.is_dir() {
            if has_game_dump_marker(&path) {
                let tokens = match_tokens(&fname);
                if !tokens.is_empty() {
                    out.push(IndexedEntry {
                        path: path.clone(),
                        tokens,
                        ext: String::new(),
                        dir_lower: Arc::clone(&dir_lower),
                        is_dump_dir: true,
                    });
                }
            }
            walk_index(&path, depth + 1, visited, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"ROM").unwrap();
    }

    #[test]
    fn discovers_multi_disk_rom_roots_and_skips_empty_scaffolds() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let sd = tmp.path().join("run_media_sd");
        let hdd = tmp.path().join("mnt_games");

        // Empty EmuDeck scaffold in home (notes only) -> should be skipped.
        touch(&home.join("Emulation/roms/n64/systeminfo.txt"));
        touch(&home.join("Emulation/roms/gc/readme.md"));

        // SD card with EmuDeck ROMs.
        touch(&sd.join("Emulation/roms/gc/Twilight Princess (USA).rvz"));
        // Secondary HDD with plain ROMs folder.
        touch(&hdd.join("ROMs/dc/Crazy Taxi (USA).gdi"));

        let roots = discover_rom_roots_under(&home, &[sd.clone(), hdd.clone()]);
        assert_eq!(roots.len(), 2, "{roots:?}");
        assert!(roots.contains(&sd.join("Emulation/roms")));
        assert!(roots.contains(&hdd.join("ROMs")));

        // Linking one drive leaves only the other as unlinked.
        let app = AppSettings {
            recomp_sources: vec![sd.join("Emulation/roms").display().to_string()],
            ..AppSettings::default()
        };
        let unlinked = unlinked_discovered_roots_from(&app, &roots);
        assert_eq!(unlinked, vec![hdd.join("ROMs")]);
    }

    #[test]
    fn single_pass_index_matches_across_multiple_drives() {
        let tmp = tempfile::tempdir().unwrap();
        let sd = tmp.path().join("sd/Emulation/roms");
        let hdd = tmp.path().join("hdd/ROMs");

        touch(&sd.join("gc/The Legend of Zelda Twilight Princess (USA).rvz"));
        touch(&sd.join("n64/Ocarina of Time (USA).z64"));
        touch(&hdd.join("dc/Crazy Taxi (USA).gdi"));
        touch(&hdd.join("ps2/Jak II (USA).iso"));

        let app = AppSettings {
            rom_folders: vec![sd.display().to_string()],
            ..AppSettings::default()
        };
        let index = RomIndex::scan(&app, std::slice::from_ref(&hdd));

        assert!(index.has_match(Some("gc"), "The Legend of Zelda: Twilight Princess"));
        assert!(index.has_match(Some("n64"), "Ocarina of Time"));
        assert!(index.has_match(Some("dc"), "Crazy Taxi Recompiled"));
        assert!(index.has_match(Some("ps2"), "Jak II"));
        assert!(!index.has_match(Some("switch"), "Breath of the Wild"));
    }

    #[test]
    fn inverted_index_prefers_exact_console_dir_over_partial_match() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("roms");
        touch(&root.join("misc/Ocarina of Time (USA).z64"));
        touch(&root.join("n64/Ocarina of Time (USA).z64"));

        let app = AppSettings {
            rom_folders: vec![root.display().to_string()],
            ..AppSettings::default()
        };
        let index = RomIndex::scan(&app, &[]);
        let found = index.find_match(Some("n64"), "Ocarina of Time").unwrap();
        assert_eq!(found.path, root.join("n64/Ocarina of Time (USA).z64"));
    }
}
