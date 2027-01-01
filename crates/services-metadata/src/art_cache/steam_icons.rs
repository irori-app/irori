//! Read higher-resolution Steam shortcut icons on demand. No game directory
//! traversal, executable inspection, archive extraction, or network access.
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use image::{DynamicImage, ImageReader};
use parking_lot::Mutex;

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SHARDS: usize = 256;
const MAX_FILES: usize = 8192;
type Icons = HashMap<u32, Vec<PathBuf>>;

struct Index {
    root: PathBuf,
    modified: Option<SystemTime>,
    entries: Icons,
}

static INDEX: LazyLock<Mutex<Option<Index>>> = LazyLock::new(Default::default);

fn read_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut buf)
        .ok()?;
    (buf.len() as u64 <= limit).then_some(buf)
}

fn number(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..)?.first_chunk().copied()?,
    ))
}

// Steam v30 splits appinfo across numbered shards. Offsets are relative to
// the data block. Only accept exact icon keys and locally present file stems.
fn collect(bytes: &[u8], available: &HashMap<String, PathBuf>, out: &mut Icons) -> Option<()> {
    if number(bytes, 0)? != 0x0756442a {
        return None;
    }
    let records = number(bytes, 16)? as usize;
    let meta = number(bytes, 20)? as usize;
    let strings = number(bytes, 28)? as usize;
    let rest = bytes.get(44..)?;
    if records.checked_mul(80)? != meta {
        return None;
    }
    let (table, rest) = rest.split_at_checked(meta)?;
    let (keys, data) = rest.split_at_checked(strings)?;
    if data.len() != number(bytes, 32)? as usize {
        return None;
    }
    let tags: Vec<_> = keys
        .split(|b| *b == 0)
        .take(65536)
        .enumerate()
        .filter_map(|(i, k)| match k {
            b"clienticon" | b"linuxclienticon" | b"icon" => Some((i as u32).to_le_bytes()),
            _ => None,
        })
        .take(3)
        .collect();
    let mut end = 0;
    for entry in table.chunks_exact(80) {
        let id = number(entry, 0)?;
        let start = number(entry, 4)? as usize;
        let len = number(entry, 8)? as usize;
        // Reject overlapping records so malformed offsets cannot multiply the byte budget.
        if start < end {
            return None;
        }
        end = start.checked_add(len)?;
        let Some(record) = data.get(start..end) else {
            continue;
        };
        // Binary VDF string: type 1, 32-bit key, terminated 40-byte value.
        for field in record
            .windows(46)
            .filter(|f| f.first() == Some(&1) && f.last() == Some(&0))
        {
            if !tags.iter().any(|tag| field.get(1..5) == Some(tag)) {
                continue;
            }
            if let Some(path) = field
                .get(5..45)
                .and_then(|v| std::str::from_utf8(v).ok())
                .and_then(|stem| available.get(stem))
            {
                let matches = out.entry(id).or_default();
                if matches.len() < 3 && !matches.contains(path) {
                    matches.push(path.clone());
                }
            }
        }
    }
    Some(())
}

fn scan(dir: &Path, games: &Path) -> Icons {
    let mut available = HashMap::new();
    let mut out = Icons::new();
    let Ok(entries) = games.read_dir() else {
        return out;
    };
    for entry in entries.take(MAX_FILES).flatten() {
        let path = entry.path();
        if matches!(
            path.extension().and_then(|v| v.to_str()),
            Some("ico" | "zip")
        ) && let Some(stem) = path.file_stem().and_then(|v| v.to_str())
            && stem.len() == 40
            && stem.bytes().all(|b| b.is_ascii_hexdigit())
        {
            available.insert(stem.to_owned(), path);
        }
    }
    if available.is_empty() {
        return out;
    }
    let Ok(entries) = dir.read_dir() else {
        return out;
    };
    let mut budget = 64 * 1024 * 1024;
    for entry in entries.take(MAX_SHARDS).flatten() {
        let name = entry.file_name();
        let Some(key) = name
            .to_str()
            .and_then(|s| s.strip_prefix("appinfo_"))
            .and_then(|s| s.strip_suffix(".vdf"))
        else {
            continue;
        };
        if key.len() != 2 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if let Some(bytes) = read_file(&entry.path(), MAX_BYTES.min(budget)) {
            budget -= bytes.len() as u64;
            collect(&bytes, &available, &mut out);
        }
        if budget == 0 {
            break;
        }
    }
    out
}

/// Candidate image files for a single Steam app. Called only by the thumbnail worker.
pub(super) fn local_files(root: &Path, id: u32) -> Vec<PathBuf> {
    let games = root.join("steam/games");
    let modified = games.metadata().and_then(|m| m.modified()).ok();
    let mut cache = INDEX.lock();
    if cache
        .as_ref()
        .is_none_or(|c| c.root != root || c.modified != modified)
    {
        *cache = Some(Index {
            root: root.to_owned(),
            modified,
            entries: scan(&root.join("appcache/appinfo"), &games),
        });
    }
    let mut paths = cache
        .as_ref()
        .and_then(|c| c.entries.get(&id))
        .cloned()
        .unwrap_or_default();
    drop(cache);
    if let Some(icon) = irori_extras::shortcuts::icon::steam_hicolor_icon(&id.to_string()) {
        paths.push(icon);
    }
    paths
}

fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_height = Some(1024);
    limits.max_image_width = Some(1024);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    (image.width() == image.height() && image.width() > 0).then_some(image)
}

// Some high-resolution Linux shortcut PNGs contain the same faint stripe
// down the right and across the bottom. Match a detached alpha profile on
// both edges before scaling, leaving frames, gradients and solid art alone.
fn clean_bundle_edges(img: &mut image::RgbaImage) {
    let side = img.width();
    if side < 128 || side != img.height() {
        return;
    }
    let last = side - 1;
    let sample = |d| img.get_pixel(last - d, side / 4)[3];
    if sample(0) != 0 {
        return;
    }
    let mut peak = 0;
    let Some(depth) = (1..=(side / 24).min(16)).find(|&d| {
        let alpha = sample(d);
        peak = peak.max(alpha);
        peak >= 24 && alpha <= 4
    }) else {
        return;
    };
    if peak > 96 || depth < 4 {
        return;
    }

    let repeats = |edge: &dyn Fn(u32, u32) -> (u32, u32)| {
        let matches = (0..side)
            .filter(|&i| {
                (0..=depth).all(|d| {
                    let (x, y) = edge(i, d);
                    img.get_pixel(x, y)[3] == sample(d)
                })
            })
            .count();
        matches * 5 >= side as usize * 3
    };
    if !repeats(&|i, d| (last - d, i))
        || !repeats(&|i, d| (i, last - d))
        || repeats(&|i, d| (d, i))
        || repeats(&|i, d| (i, d))
    {
        return;
    }

    for d in 1..=depth {
        let alpha = img.get_pixel(last - d, side / 4)[3];
        for i in 0..side {
            for (x, y) in [(last - d, i), (i, last - d)] {
                let p = img.get_pixel_mut(x, y);
                if p[3] <= 96 {
                    p[3] = p[3].saturating_sub(alpha);
                }
            }
        }
    }
}

/// Decode a local ICO, PNG, or the largest suitable PNG inside a Steam Linux
/// icon bundle. ZIP entries are read in memory only.
pub(super) fn read_icon(path: &Path) -> Option<DynamicImage> {
    let bytes = read_file(path, MAX_BYTES)?;
    if !bytes.starts_with(b"PK\x03\x04") {
        return decode(&bytes);
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    if archive.len() > 32 {
        return None;
    }
    let mut best = None;
    let mut budget = MAX_BYTES;
    for i in 0..archive.len() {
        let Ok(file) = archive.by_index(i) else {
            continue;
        };
        if file.size() > budget || !file.name().is_ok_and(|n| n.ends_with(".png")) {
            continue;
        }
        let mut bytes = Vec::new();
        file.take(budget + 1).read_to_end(&mut bytes).ok()?;
        budget = budget.checked_sub(bytes.len() as u64)?;
        if let Some(img) = decode(&bytes)
            && best
                .as_ref()
                .is_none_or(|b: &DynamicImage| img.width() > b.width())
        {
            best = Some(img);
        }
    }
    if let Some(img) = best.as_mut().and_then(DynamicImage::as_mut_rgba8) {
        clean_bundle_edges(img);
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn shards_match_cached_icons_only_with_the_right_key_and_id() {
        let hash = "a".repeat(40);
        let path = PathBuf::from("icon.ico");
        let available = HashMap::from([(hash.clone(), path.clone())]);
        let keys = b"other\0clienticon\0";
        let mut b = vec![0; 124];
        for (offset, n) in [
            (0, 0x0756442au32),
            (16, 1),
            (20, 80),
            (28, keys.len() as u32),
            (32, 46),
            (44, 570),
            (52, 46),
        ] {
            b[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
        }
        b.extend(keys);
        b.extend([1, 1, 0, 0, 0]);
        b.extend(hash.as_bytes());
        b.push(0);
        let mut icons = Icons::new();
        collect(&b, &available, &mut icons).unwrap();
        assert_eq!(icons.get(&570), Some(&vec![path]));
        for len in 0..b.len() {
            assert!(collect(&b[..len], &available, &mut Icons::new()).is_none());
        }
        b[125 + keys.len()] = 0;
        let mut icons = Icons::new();
        collect(&b, &available, &mut icons).unwrap();
        assert!(icons.is_empty());
    }

    #[test]
    fn reads_biggest_png_in_memory_and_ignores_corrupt_icons() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for side in [16, 128, 32] {
            writer
                .start_file(
                    format!("{side}.png"),
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            let mut png = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(side, side)
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            writer.write_all(png.get_ref()).unwrap();
        }
        writer.finish().unwrap();
        assert_eq!(read_icon(&path).unwrap().width(), 128);
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        std::fs::write(&path, b"not an image").unwrap();
        assert!(read_icon(&path).is_none());
    }

    fn bundle_icon(image: &image::RgbaImage) -> image::RgbaImage {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("icon.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        writer
            .start_file("icon.png", zip::write::SimpleFileOptions::default())
            .unwrap();
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        writer.write_all(png.get_ref()).unwrap();
        writer.finish().unwrap();
        read_icon(&path).unwrap().into_rgba8()
    }

    fn striped_icon() -> image::RgbaImage {
        let band = [0, 5, 15, 37, 67, 60, 30, 13, 3];
        image::RgbaImage::from_fn(256, 256, |x, y| {
            let inset = 255 - x.max(y);
            if let Some(&alpha) = band.get(inset as usize) {
                image::Rgba([210, 30, 20, alpha])
            } else {
                image::Rgba([10, 90, 170, if x > 20 && y > 20 { 255 } else { 0 }])
            }
        })
    }

    #[test]
    fn removes_paired_edge_stripes_from_the_bundle_before_filtering() {
        let mut icon = striped_icon();
        icon.put_pixel(251, 30, image::Rgba([255, 255, 255, 220]));
        let clean = bundle_icon(&icon);
        assert_eq!(clean.get_pixel(251, 30), icon.get_pixel(251, 30));
        assert_eq!(clean.get_pixel(246, 246), icon.get_pixel(246, 246));
        for d in 0..9 {
            assert_eq!(clean.get_pixel(255 - d, 60)[3], 0);
            assert_eq!(clean.get_pixel(60, 255 - d)[3], 0);
        }
    }

    #[test]
    fn keeps_a_single_rule_a_symmetric_frame_and_a_soft_shadow() {
        let mut icon = striped_icon();
        for x in 0..247 {
            for y in 247..256 {
                icon.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
            }
        }
        assert_eq!(bundle_icon(&icon), icon);
        let mut frame = striped_icon();
        for y in 0..256 {
            for x in 0..9 {
                frame.put_pixel(x, y, *frame.get_pixel(255 - x, y));
            }
        }
        assert_eq!(bundle_icon(&frame), frame);
        let shadow = image::RgbaImage::from_fn(256, 256, |x, y| {
            image::Rgba([0, 0, 0, ((255 - x.max(y)) * 12).min(255) as u8])
        });
        assert_eq!(bundle_icon(&shadow), shadow);
    }
}
