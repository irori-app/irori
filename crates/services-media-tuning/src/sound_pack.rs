//! Custom Big Picture UI navigation sound pack file resolver.
//!
//! Scans a user-chosen folder for `.wav` files matching candidate cue names
//! (supporting both Irori native names and Steam Deck AudioLoader packs),
//! cached by `(folder_path, mtime)` so repeated UI navigation incurs zero
//! directory scans.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use once_cell::sync::Lazy;
use parking_lot::Mutex;

struct CachedPack {
    dir: PathBuf,
    mtime: Option<SystemTime>,
    files: HashMap<String, PathBuf>,
}

static PACK_CACHE: Lazy<Mutex<Option<CachedPack>>> = Lazy::new(|| Mutex::new(None));

fn scan_wav_files(dir: &Path) -> HashMap<String, PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".wav") {
            map.insert(lower, path);
        }
    }
    map
}

/// Resolve the first matching `.wav` filename from `candidates` inside `dir`,
/// caching directory contents by `(dir, mtime)`.
pub fn resolve_sound_pack_cue(dir: &Path, candidates: &[&str]) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let mtime = std::fs::metadata(dir).ok().and_then(|m| m.modified().ok());
    let mut guard = PACK_CACHE.lock();
    let needs_scan = match guard.as_ref() {
        Some(cached) => cached.dir != dir || cached.mtime != mtime,
        None => true,
    };
    if needs_scan {
        *guard = Some(CachedPack {
            dir: dir.to_path_buf(),
            mtime,
            files: scan_wav_files(dir),
        });
    }
    let files = &guard.as_ref()?.files;
    candidates.iter().find_map(|name| files.get(*name).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_matching_wavs_case_insensitively() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("move.wav"), b"RIFF").unwrap();
        std::fs::write(dir.path().join("DECK_UI_TAB_TRANSITION_01.WAV"), b"RIFF").unwrap();

        assert_eq!(
            resolve_sound_pack_cue(dir.path(), &["move.wav", "deck_ui_navigation.wav"]),
            Some(dir.path().join("move.wav"))
        );
        assert_eq!(
            resolve_sound_pack_cue(dir.path(), &["tab.wav", "deck_ui_tab_transition_01.wav"]),
            Some(dir.path().join("DECK_UI_TAB_TRANSITION_01.WAV"))
        );
        assert_eq!(resolve_sound_pack_cue(dir.path(), &["bump.wav"]), None);
    }
}
