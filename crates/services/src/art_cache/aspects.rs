//! Persisted aspect-ratio index (`digest -> height / width`) for the on-disk
//! art cache (`<cache>/images/aspects.json`).
//!
//! Loading this compact map once asynchronously at startup allows
//! `ArtStore::get_cover()` to compute the exact width bucket in O(1) RAM and
//! resolve already-cached thumbnails synchronously on frame 1 without spawning
//! per-tile blocking header probes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;

/// Upper bound on persisted aspect entries to keep startup read and disk size
/// strictly bounded (~350 KiB worst case for 16,384 entries).
pub const MAX_ASPECT_ENTRIES: usize = 16_384;

fn aspects_path_in(images_dir: &Path) -> PathBuf {
    images_dir.join("aspects.json")
}

/// Default location of the persisted aspect-ratio index (`<cache>/images/aspects.json`).
pub fn aspects_path() -> PathBuf {
    aspects_path_in(&irori_core::Paths::get().images_dir())
}

fn sanitize(raw: HashMap<String, f32>) -> HashMap<String, f32> {
    raw.into_iter()
        .filter(|(k, v)| {
            k.len() == 24 && k.bytes().all(|b| b.is_ascii_hexdigit()) && v.is_finite() && *v > 0.0
        })
        .take(MAX_ASPECT_ENTRIES)
        .collect()
}

/// Load persisted aspect ratios from `images_dir/aspects.json`, returning an
/// empty map when missing or unreadable.
pub fn load_aspects_from(images_dir: &Path) -> HashMap<String, f32> {
    let path = aspects_path_in(images_dir);
    let raw: HashMap<String, f32> = irori_core::json_store::read_or_default(&path);
    sanitize(raw)
}

/// Load persisted aspect ratios from the default art cache directory.
pub fn load_aspects() -> HashMap<String, f32> {
    load_aspects_from(&irori_core::Paths::get().images_dir())
}

/// Atomically persist `aspects` under `images_dir/aspects.json`.
pub fn save_aspects_to(images_dir: &Path, aspects: &HashMap<String, f32>) -> Result<()> {
    let clean = sanitize(aspects.clone());
    let path = aspects_path_in(images_dir);
    irori_core::json_store::write_compact(&path, &clean)
}

/// Atomically persist `aspects` to the default art cache directory.
pub fn save_aspects(aspects: &HashMap<String, f32>) -> Result<()> {
    save_aspects_to(&irori_core::Paths::get().images_dir(), aspects)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_digest(n: usize) -> String {
        format!("{n:024x}")
    }

    #[test]
    fn aspects_round_trip_and_reject_invalid_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut map = HashMap::new();
        map.insert(hex_digest(1), 1.5);
        map.insert(hex_digest(2), 1240.0 / 3840.0);
        map.insert("short".to_string(), 1.0);
        map.insert(hex_digest(3), 0.0);
        map.insert(hex_digest(4), -1.2);
        map.insert(hex_digest(5), f32::NAN);
        map.insert(hex_digest(6), f32::INFINITY);

        save_aspects_to(dir.path(), &map).expect("save aspects");
        let loaded = load_aspects_from(dir.path());
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded.get(&hex_digest(1)), Some(&1.5));
        assert!((loaded[&hex_digest(2)] - (1240.0 / 3840.0)).abs() < 1e-6);
    }

    #[test]
    fn missing_file_returns_empty_map() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(load_aspects_from(dir.path()).is_empty());
    }

    #[test]
    fn sanitize_enforces_entry_cap() {
        let map: HashMap<String, f32> = (0..(MAX_ASPECT_ENTRIES + 64))
            .map(|i| (hex_digest(i), 1.5))
            .collect();
        let cleaned = sanitize(map);
        assert_eq!(cleaned.len(), MAX_ASPECT_ENTRIES);
    }
}
