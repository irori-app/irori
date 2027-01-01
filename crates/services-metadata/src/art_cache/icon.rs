//! Desktop library icon derivatives. Only requested icons enter this pipeline.
//! Reuse the art scheduler, decode budget, original downloads and disk LRU.
mod adaptive;

use std::future::Future;
use std::path::{Path, PathBuf};

use super::steam_icons;
use anyhow::Result;
use image::{DynamicImage, GenericImageView as _, ImageReader, RgbaImage, imageops::FilterType};
use irori_core::{ArtSlotKind, GameId, Runner};

use super::paths::{icon_path, local_path, original_path, write_atomic};
use super::pipeline::{self, DECODES, ProducedThumb};
use crate::MetadataService;

/// Preferred native source side before downscaling to the requested physical size.
const PREFERRED_NATIVE_SIDE: u32 = 256;

fn steam_id(path: &Path) -> Option<(&Path, u32)> {
    // The store also recognises a single version directory below the app ID.
    let dir = path.parent()?;
    for app in [dir, dir.parent()?] {
        let Some(cache) = app.parent() else {
            continue;
        };
        if cache.is_absolute() && cache.ends_with("appcache/librarycache") {
            return Some((
                cache.parent()?.parent()?,
                app.file_name()?.to_str()?.parse().ok()?,
            ));
        }
    }
    None
}

fn alternatives(service: &MetadataService, source: &Path) -> Vec<PathBuf> {
    let Some((root, id)) = steam_id(source) else {
        return Vec::new();
    };
    let mut files = steam_icons::local_files(root, id);
    // Only reuse artwork already learned and cached by the existing opt-in
    // integration. Never send a game title or start a second download here.
    if let Some(url) = service.learned_art_slot(
        &GameId::new(Runner::Steam, id.to_string()),
        ArtSlotKind::Icon,
    ) && let Some((host, path)) = url.strip_prefix("https://").and_then(|s| s.split_once('/'))
        && host.ends_with(".steamgriddb.com")
        && path.starts_with("icon/")
    {
        files.push(original_path(&url));
    }
    files
}

fn corner_backdrop(img: &RgbaImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return [0; 3];
    }
    let corners = [
        img.get_pixel(0, 0),
        img.get_pixel(w - 1, 0),
        img.get_pixel(0, h - 1),
        img.get_pixel(w - 1, h - 1),
    ];
    let mut sum = [0u32; 3];
    for p in corners {
        for c in 0..3 {
            sum[c] += u32::from(p[c]);
        }
    }
    [(sum[0] / 4) as u8, (sum[1] / 4) as u8, (sum[2] / 4) as u8]
}

fn composite_backdrop(img: &RgbaImage, bg: [u8; 3]) -> RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let a = u32::from(p[3]);
        if a == 255 {
            continue;
        }
        let inv = 255 - a;
        for c in 0..3 {
            p[c] = ((u32::from(p[c]) * a + u32::from(bg[c]) * inv + 127) / 255) as u8;
        }
        p[3] = 255;
    }
    out
}

// A Steam shortcut can still depict an older release of the same app ID.
// Compare coarse colour blocks; for transparent candidates also test
// composited over the original's corner backdrop so genuine cutouts are not
// penalised by alpha bleeding during downscale.
fn resembles(original: &DynamicImage, candidate: &DynamicImage) -> bool {
    let a = original.thumbnail_exact(8, 8).into_rgba8();
    let b = candidate.thumbnail_exact(8, 8).into_rgba8();
    let mut samples = 0;
    let mut error = 0u32;
    let mut has_transparency = false;
    for (x, y) in a.pixels().zip(b.pixels()) {
        if y[3] < 255 {
            has_transparency = true;
        }
        if x[3] < 128 || y[3] < 128 {
            continue;
        }
        for c in 0..3 {
            error += u32::from(x[c].abs_diff(y[c]));
        }
        samples += 3;
    }
    if samples == 0 {
        return false;
    }
    if error <= 64 * samples {
        return true;
    }
    if !has_transparency {
        return false;
    }
    let cand_rgba = candidate.to_rgba8();
    for bg in [corner_backdrop(&a), [0, 0, 0]] {
        let comp = DynamicImage::ImageRgba8(composite_backdrop(&cand_rgba, bg))
            .thumbnail_exact(8, 8)
            .into_rgba8();
        let mut comp_err = 0u32;
        let mut comp_n = 0u32;
        for (x, y) in a.pixels().zip(comp.pixels()) {
            if x[3] < 128 {
                continue;
            }
            for c in 0..3 {
                comp_err += u32::from(x[c].abs_diff(y[c]));
            }
            comp_n += 3;
        }
        if comp_n > 0 && comp_err <= 52 * comp_n {
            return true;
        }
    }
    false
}

// Reject a large file that is strictly a nearest-neighbour integer blow-up of
// a tiny source (no genuine detail added beyond the original).
fn is_nearest_blowup(candidate: &DynamicImage, base_side: u32) -> bool {
    let (w, h) = candidate.dimensions();
    if w != h
        || base_side == 0
        || base_side > 48
        || w < base_side * 4
        || !w.is_multiple_of(base_side)
    {
        return false;
    }
    let scale = w / base_side;
    let first = candidate.get_pixel(0, 0);
    let mut varied = false;
    for (x, y, p) in candidate.pixels() {
        if p != candidate.get_pixel(x - x % scale, y - y % scale) {
            return false;
        }
        varied |= p != first;
    }
    varied
}

fn read_original(source: &Path) -> Result<DynamicImage> {
    // Program and store artwork may itself be a multi-size container.
    if source
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ico") || ext.eq_ignore_ascii_case("icns"))
        && let Some(icon) = steam_icons::read_icon(source)
    {
        return Ok(icon);
    }
    let mut reader = ImageReader::open(source)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?)
}

fn source_image(source: &Path, files: &[PathBuf], width: u32) -> Result<DynamicImage> {
    let original = read_original(source);
    let mut best: Option<DynamicImage> = None;
    let base_side = original
        .as_ref()
        .map_or(0, |img| img.width().max(img.height()));
    let goal = width.max(PREFERRED_NATIVE_SIDE);
    for file in files {
        let side = best.as_ref().map_or(base_side, DynamicImage::width);
        if side >= goal {
            break;
        }
        if let Some(candidate) = steam_icons::read_icon(file)
            && candidate.width() > side
            && candidate.pixels().any(|(_, _, p)| p[3] != 0)
            && !is_nearest_blowup(&candidate, base_side)
            && original
                .as_ref()
                .map_or(true, |img| resembles(img, &candidate))
        {
            best = Some(candidate);
        }
    }
    best.map_or(original, Ok)
}

// Sharpen only mid-contrast opaque edges. The local envelope and a small
// correction cap prevent bright outlines, clipped colours and amplified noise.
fn sharpen(image: &mut RgbaImage) {
    let (w, h) = image.dimensions();
    if w < 3 || h < 3 {
        return;
    }
    let input = image.clone();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let centre = input.get_pixel(x, y);
            if centre[3] != 255 {
                continue;
            }
            let neighbours = [
                input.get_pixel(x - 1, y),
                input.get_pixel(x + 1, y),
                input.get_pixel(x, y - 1),
                input.get_pixel(x, y + 1),
            ];
            if neighbours.iter().any(|p| p[3] != 255) {
                continue;
            }
            let output = image.get_pixel_mut(x, y);
            for channel in 0..3 {
                let value = i32::from(centre[channel]);
                let [a, b, c, d] = neighbours.map(|p| i32::from(p[channel]));
                let low = a.min(b).min(c).min(d);
                let high = a.max(b).max(c).max(d);
                let contrast = high - low;
                if contrast < 10 {
                    continue;
                }
                let gain = (220 - contrast).clamp(0, 128);
                let delta = ((4 * value - a - b - c - d) * gain / 1024).clamp(-9, 9);
                output[channel] = (value + delta).clamp(low.min(value), high.max(value)) as u8;
            }
        }
    }
}

fn resample(img: DynamicImage, width: u32) -> (RgbaImage, bool) {
    let longest = img.width().max(img.height());
    let mut rgba = img.into_rgba8();
    let transparent = rgba.pixels().any(|p| p[3] < 255);
    if longest == width {
        return (rgba, transparent);
    }
    if longest <= 64 && width * 2 >= longest * 3 && rgba.width().min(rgba.height()) >= 8 {
        let style = adaptive::classify(&rgba);
        return (
            adaptive::magnify(rgba, width, style, transparent),
            transparent,
        );
    }
    // Filter premultiplied colours so hidden RGB cannot leak outside a symbol.
    if transparent {
        for p in rgba.pixels_mut() {
            let a = u16::from(p[3]);
            for c in &mut p.0[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    let mut resized = DynamicImage::ImageRgba8(rgba)
        .resize(width, width, FilterType::Lanczos3)
        .into_rgba8();
    if transparent {
        for p in resized.pixels_mut() {
            let a = u16::from(p[3]);
            for c in &mut p.0[..3] {
                *c = (u16::from(*c) * 255 + a / 2)
                    .checked_div(a)
                    .unwrap_or(0)
                    .min(255) as u8;
            }
        }
    }
    if width * 4 >= longest * 5 {
        sharpen(&mut resized);
    }
    (resized, transparent)
}

fn produce(
    source: &Path,
    files: &[PathBuf],
    width: u32,
    outputs: &[PathBuf; 2],
) -> Result<ProducedThumb> {
    let (image, transparent) = resample(source_image(source, files, width)?, width);
    let path = outputs[usize::from(transparent)].clone();
    write_atomic(&path, |tmp| {
        image.save_with_format(tmp, image::ImageFormat::Png)?;
        Ok(())
    })?;
    Ok(ProducedThumb {
        path,
        from_disk: false,
    })
}

impl MetadataService {
    /// Build only the visible size of a library icon, asynchronously.
    pub async fn resolve_library_icon<F, Fut, G>(
        &self,
        url: &str,
        width: u32,
        acquire: F,
    ) -> Result<ProducedThumb>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<G>>,
    {
        let width = width.clamp(1, 224);
        let local = local_path(url);
        if local.as_deref().is_some_and(irori_core::util::is_svg_path) {
            return pipeline::resolve_thumb(url, super::paths::bucket(width), true, acquire).await;
        }
        let outputs = [icon_path(url, width, false), icon_path(url, width, true)];
        let service = self.clone();
        let (hit, files, outputs) = irori_core::task::spawn_blocking(move || {
            let files = local
                .as_deref()
                .map(|path| alternatives(&service, path))
                .unwrap_or_default();
            let hit = outputs
                .iter()
                .filter_map(|path| Some((path, path.metadata().ok()?.modified().ok()?)))
                .max_by_key(|(_, time)| *time)
                .filter(|(_, stamp)| {
                    local
                        .iter()
                        .chain(&files)
                        .all(|s| s.metadata().and_then(|m| m.modified()).ok() <= Some(*stamp))
                })
                .map(|(path, _)| path.clone());
            (hit, files, outputs)
        })
        .await?;
        if let Some(path) = hit {
            return Ok(ProducedThumb {
                path,
                from_disk: true,
            });
        }
        let source = pipeline::original(url, acquire).await?;
        let _permit = DECODES.clone().acquire_owned().await?;
        irori_core::task::spawn_blocking(move || produce(&source, &files, width, &outputs)).await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn steam_paths_are_identified_without_probing_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            steam_id(&dir.path().join("appcache/librarycache/570/abc.jpg")),
            Some((dir.path(), 570))
        );
        assert_eq!(
            steam_id(&dir.path().join("appcache/librarycache/570/rev/abc.jpg")),
            Some((dir.path(), 570))
        );
        assert!(steam_id(&dir.path().join("appcache/librarycache/570/a/b/abc.jpg")).is_none());
        assert!(steam_id(&dir.path().join("custom/570/abc.jpg")).is_none());
        assert!(steam_id(&dir.path().join("appcache/librarycache/oops/abc.jpg")).is_none());
    }

    #[test]
    fn chooses_highest_native_icon_past_target_width_and_falls_back_if_it_breaks() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("small.png");
        let mid = dir.path().join("mid.png");
        let large = dir.path().join("large.png");
        DynamicImage::new_rgb8(32, 32).save(&src).unwrap();
        DynamicImage::new_rgb8(48, 48).save(&mid).unwrap();
        DynamicImage::new_rgb8(256, 256).save(&large).unwrap();
        let files = [mid.clone(), large.clone()];
        assert_eq!(source_image(&src, &files, 72).unwrap().width(), 256);
        // Even for a compact 40 px thumbnail, prefer native 256 px over 48 px.
        assert_eq!(source_image(&src, &files, 40).unwrap().width(), 256);
        std::fs::write(&large, b"broken").unwrap();
        assert_eq!(source_image(&src, &files, 72).unwrap().width(), 48);
        std::fs::write(&mid, b"broken").unwrap();
        assert_eq!(source_image(&src, &files, 72).unwrap().width(), 32);
        std::fs::write(&src, b"broken").unwrap();
        assert!(source_image(&src, &files, 72).is_err());
    }

    #[test]
    fn rejects_nearest_neighbour_fake_256_upscale_of_tiny_source() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("orig32.png");
        let fake = dir.path().join("fake256.png");
        let orig = RgbaImage::from_fn(32, 32, |x, y| {
            if (x + y) % 2 == 0 {
                Rgba([220, 40, 20, 255])
            } else {
                Rgba([20, 30, 50, 255])
            }
        });
        orig.save(&src).unwrap();
        DynamicImage::ImageRgba8(orig)
            .resize(256, 256, FilterType::Nearest)
            .save(&fake)
            .unwrap();
        assert_eq!(source_image(&src, &[fake], 72).unwrap().width(), 32);
    }

    #[test]
    fn preserves_aspect_and_keeps_hidden_red_out_of_transparent_edges() {
        let src = RgbaImage::from_fn(32, 16, |x, _| {
            if x < 16 {
                Rgba([255, 0, 0, 0])
            } else {
                Rgba([0, 255, 0, 255])
            }
        });
        let (out, alpha) = resample(src.into(), 72);
        assert!(alpha);
        assert_eq!(out.dimensions(), (72, 36));
        assert!(out.pixels().all(|p| p[0] == 0));
        assert!(out.pixels().any(|p| p[3] > 0 && p[3] < 255));
    }

    #[test]
    fn rejects_a_different_shortcut_design_and_accepts_transparent_cutout_matching_backdrop() {
        let a = DynamicImage::new_rgb8(32, 32);
        let b =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(128, 128, Rgba([240, 200, 180, 255])));
        assert!(!resembles(&a, &b));
        assert!(resembles(&a, &DynamicImage::new_rgb8(128, 128)));
        assert!(!resembles(&a, &DynamicImage::new_rgba8(256, 256)));

        let orig = DynamicImage::ImageRgba8(RgbaImage::from_fn(32, 32, |x, y| {
            if (8..24).contains(&x) && (8..24).contains(&y) {
                Rgba([190, 195, 200, 255])
            } else {
                Rgba([60, 60, 60, 255])
            }
        }));
        let cutout = DynamicImage::ImageRgba8(RgbaImage::from_fn(256, 256, |x, y| {
            if (64..192).contains(&x) && (64..192).contains(&y) {
                Rgba([190, 195, 200, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        }));
        assert!(resembles(&orig, &cutout));
    }

    #[test]
    fn adaptive_sharpening_respects_the_envelope_and_flat_colours() {
        let mut img = RgbaImage::from_fn(9, 5, |x, _| {
            Rgba([
                match x {
                    0..=3 => 100,
                    4 => 130,
                    _ => 140,
                },
                50,
                200,
                255,
            ])
        });
        let old = img.clone();
        sharpen(&mut img);
        assert_ne!(old, img);
        for (a, b) in old.pixels().zip(img.pixels()) {
            assert!(a[0].abs_diff(b[0]) <= 9);
            assert!((100..=140).contains(&b[0]));
            assert_eq!(a.0[1..], b.0[1..]);
        }
    }

    #[test]
    fn magnified_pixel_art_preserves_palette_and_pixel_boundaries() {
        let src = RgbaImage::from_fn(24, 24, |x, y| {
            if (x / 3 + y / 4) % 2 == 0 {
                Rgba([255, 185, 0, 255])
            } else {
                Rgba([22, 0, 80, 255])
            }
        });
        let (out, _) = resample(src.clone().into(), 72);
        for (x, y, p) in out.enumerate_pixels() {
            assert_eq!(p, src.get_pixel(x / 3, y / 3));
        }
    }
}
