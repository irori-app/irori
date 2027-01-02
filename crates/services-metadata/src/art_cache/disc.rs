//! Pick a square crop for the printable annulus, using a small contrast map.
use image::{GrayImage, ImageFormat};
use std::{io::Cursor, path::Path};

/// Read only an already resized thumbnail on a blocking worker. Return None for
/// a centered crop so GPUI can reuse the existing image without re-encoding.
pub fn framed_disc(path: &Path) -> Option<Vec<u8>> {
    let source = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let (w, h) = source.into_dimensions().ok()?;
    let side = w.min(h);
    if side < 32 || w == h || w.max(h) > 4096 {
        return None;
    }
    let image = image::open(path).ok()?;
    let map = image.thumbnail(128, 128).to_luma8();
    let shift = offset(&map);
    if shift.abs() < 0.035 {
        return None;
    }
    let start = |span: u32| ((span - side) as f32 * (0.5 + shift)).round() as u32;
    let crop = image.crop_imm(start(w), start(h), side, side);
    let mut bytes = Cursor::new(Vec::new());
    crop.write_to(&mut bytes, ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

// Fraction of the available travel relative to the centered position.
fn offset(map: &GrayImage) -> f32 {
    let (w, h) = map.dimensions();
    let side = w.min(h) as f32;
    if side < 8. || w == h {
        return 0.;
    }
    let travel = w.abs_diff(h) as f32 / side;
    let mut features = Vec::new();
    let lum = |x, y| f32::from(map.get_pixel(x, y)[0]);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let edge =
                (lum(x + 1, y) - lum(x - 1, y)).abs() + (lum(x, y + 1) - lum(x, y - 1)).abs();
            // Preserve bright lettering even where the stroke is wider than the gradient.
            let edge = edge + 8.0 * (lum(x, y) - 210.).max(0.);
            if edge < 24. {
                continue;
            }
            let dx = (x as f32 + 0.5 - w as f32 / 2.) / side;
            let dy = (y as f32 + 0.5 - h as f32 / 2.) / side;
            let (along, across) = if h > w { (dy, dx) } else { (dx, dy) };
            let weight = edge.min(200.) * (1. - across.abs()) * (1. - along.abs().min(0.85));
            features.push((along, across * across, weight));
        }
    }
    // Disc radius 0.5, opaque hub radius 0.105. Smooth transitions keep
    // details clear of the two edges instead of sitting right on them.
    let mut best = (0.0_f32, f32::NEG_INFINITY);
    for step in -16..=16 {
        let fraction = step as f32 / 32.;
        let delta = fraction * travel;
        let mut score = 0.;
        for &(along, cross2, weight) in &features {
            let radius = ((along - delta).powi(2) + cross2).sqrt();
            let visible = ((0.50 - radius) / 0.09).clamp(0., 1.);
            let hub = ((0.15 - radius) / 0.07).clamp(0., 1.);
            // Protect horizontal text and eye lines extending either side of the hub.
            let band = ((0.16 - (along - delta).abs()) / 0.1).clamp(0., 1.) * (1. - 4. * cross2);
            // Penalize moving previously legible detail past the outer rim.
            let loss =
                (((0.46 - (along * along + cross2).sqrt()) / 0.10).clamp(0., 1.) - visible).max(0.);
            score += weight * (visible - 2. * loss - 2.0 * hub - 1.2 * band - 0.95 * delta * delta);
        }
        if score > best.1 || (score == best.1 && fraction.abs() < best.0.abs()) {
            best = (fraction, score);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_square_and_featureless_covers_centered() {
        assert_eq!(offset(&GrayImage::new(96, 128)), 0.);
        assert_eq!(
            offset(&GrayImage::from_fn(96, 96, |x, y| image::Luma([
                (x + y) as u8
            ]))),
            0.
        );
    }
    #[test]
    fn clears_the_hub_without_cropping_out_the_subject() {
        let portrait = GrayImage::from_fn(80, 120, |x, y| {
            image::Luma([if (34..46).contains(&x) && (57..63).contains(&y) {
                255
            } else {
                0
            }])
        });
        for map in [portrait.clone(), image::imageops::rotate90(&portrait)] {
            let movement = offset(&map).abs() * 40.;
            assert!((11.5..=20.).contains(&movement));
        }
    }
    #[test]
    fn follows_off_center_detail_in_both_directions() {
        let top = GrayImage::from_fn(80, 120, |x, y| {
            image::Luma([if (30..50).contains(&x) && (12..20).contains(&y) {
                255
            } else {
                0
            }])
        });
        assert!(offset(&top) < 0.);
        assert!(offset(&image::imageops::flip_vertical(&top)) > 0.);
    }
}
