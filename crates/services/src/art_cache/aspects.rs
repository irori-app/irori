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
fn load_aspects_from(images_dir: &Path) -> HashMap<String, f32> {
    let path = aspects_path_in(images_dir);
    let raw: HashMap<String, f32> = irori_core::json_store::read_or_default(&path);
    sanitize(raw)
}

/// Load persisted aspect ratios from the default art cache directory.
pub fn load_aspects() -> HashMap<String, f32> {
    load_aspects_from(&irori_core::Paths::get().images_dir())
}

/// Atomically persist `aspects` under `images_dir/aspects.json`.
fn save_aspects_to(images_dir: &Path, aspects: &HashMap<String, f32>) -> Result<()> {
    let clean = sanitize(aspects.clone());
    let path = aspects_path_in(images_dir);
    irori_core::json_store::write_compact(&path, &clean)
}

/// Atomically persist `aspects` to the default art cache directory.
pub fn save_aspects(aspects: &HashMap<String, f32>) -> Result<()> {
    save_aspects_to(&irori_core::Paths::get().images_dir(), aspects)
}

#[cfg(test)]
#[path = "aspects_tests.rs"]
mod tests;
