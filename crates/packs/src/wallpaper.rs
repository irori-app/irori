//! Worker-only static artwork. Never hand an untrusted pack path to the renderer.
use crate::{parse_hex_rgba, validate::read_pack_file};
use anyhow::{Result, ensure};
use image::{ImageFormat, ImageReader, Rgba, RgbaImage};
use std::{io::Cursor, path::Path};

const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Worker output in render byte order, before allocating a GPU image.
pub enum Decoded {
    Solid(Option<[u8; 4]>),
    Art {
        blur: Option<f32>,
        dim: Option<f32>,
    },
    Texture {
        bgra: RgbaImage,
        tones: [[u8; 3]; 2],
        strength: f32,
        mode: Option<String>,
        gradient: bool,
    },
}

pub fn prepare(pack: &crate::composition::LoadedDesktopPack, tv: bool) -> Result<Option<Decoded>> {
    use crate::WallpaperSpec;
    let Some(pack) = pack.background_source(tv) else {
        return Ok(None);
    };
    let (mut rgba, strength, fit, gradient) = match pack.wallpaper(tv).as_deref() {
        None => return Ok(None),
        Some(WallpaperSpec::Solid { color }) => {
            let color = color
                .as_deref()
                .map(parse_hex_rgba)
                .transpose()?
                .map(|(r, g, b, a)| [r, g, b, a]);
            return Ok(Some(Decoded::Solid(color)));
        }
        Some(WallpaperSpec::GameArt { blur_px, dim }) => {
            return Ok(Some(Decoded::Art {
                blur: *blur_px,
                dim: *dim,
            }));
        }
        Some(WallpaperSpec::Gradient { stops, angle }) => {
            (gradient(stops, *angle)?, 1., Some("fill".into()), true)
        }
        Some(WallpaperSpec::Image {
            path,
            fit: mode,
            blur_px,
            opacity,
            dim,
        }) => {
            let weight =
                opacity.unwrap_or(1.).clamp(0., 1.) * (1. - dim.unwrap_or(0.).clamp(0., 0.95));
            (
                picture(&pack.dir, path, blur_px.unwrap_or(16.))?,
                weight,
                mode.clone(),
                false,
            )
        }
    };
    let tones = bounds(&rgba);
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Some(Decoded::Texture {
        bgra: rgba,
        tones,
        strength,
        mode: fit,
        gradient,
    }))
}

pub fn picture(root: &Path, path: &str, blur: f32) -> Result<RgbaImage> {
    let bytes = read_pack_file(root, path, MAX_BYTES)?;
    decode(&bytes, blur)
}

fn decode(bytes: &[u8], blur: f32) -> Result<RgbaImage> {
    let format = image::guess_format(bytes)?;
    ensure!(
        matches!(
            format,
            ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif
        ),
        "use a PNG, JPEG, GIF or WebP wallpaper"
    );
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let (w, h) = reader().into_dimensions()?;
    ensure!(
        w > 0 && h > 0 && w <= 8192 && h <= 8192 && w as u64 * h as u64 <= 16_777_216,
        "wallpaper exceeds 8192 pixels per side or 16 megapixels"
    );
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(96 * 1024 * 1024);
    limits.max_image_width = Some(w);
    limits.max_image_height = Some(h);
    let mut source = reader();
    source.limits(limits);
    let decoded = source.decode()?;
    let blur = blur.clamp(0., 64.);
    let (width, height) = if blur >= 4. { (640, 400) } else { (1600, 1000) };
    let scaled = if w > width || h > height {
        decoded.thumbnail(width, height)
    } else {
        decoded
    };
    let mut rgba = scaled.into_rgba8();
    if blur > 0. {
        let sigma = (blur * rgba.width() as f32 / 1600.).clamp(0.3, 26.);
        rgba = image::imageops::fast_blur(&rgba, sigma);
    }
    Ok(rgba)
}

// A small texture covers every stop and any angle in one draw, even on renderers
// that only support two stops per native gradient.
pub fn gradient(stops: &[String], angle: u16) -> Result<RgbaImage> {
    ensure!(
        (2..=8).contains(&stops.len()) && angle <= 360,
        "invalid gradient"
    );
    let colors = stops
        .iter()
        .map(|c| {
            let (r, g, b, a) = parse_hex_rgba(c)?;
            Ok([r, g, b, a])
        })
        .collect::<Result<Vec<_>>>()?;
    let (sin, cos) = f32::from(angle).to_radians().sin_cos();
    let extent = sin.abs() + cos.abs();
    const N: u32 = 192;
    let factor = (N - 1) as f32;
    Ok(RgbaImage::from_fn(N, N, |x, y| {
        let u = (x as f32 / factor - 0.5) * sin - (y as f32 / factor - 0.5) * cos;
        let t = (u / extent + 0.5).clamp(0., 1.) * (colors.len() - 1) as f32;
        let i = (t as usize).min(colors.len() - 2);
        let f = t - i as f32;
        Rgba(std::array::from_fn(|k| {
            ((1. - f) * colors[i][k] as f32 + f * colors[i + 1][k] as f32).round() as u8
        }))
    }))
}

/// Conservative channel bounds also cover linear interpolation during scaling.
pub fn bounds(image: &RgbaImage) -> [[u8; 3]; 2] {
    let (mut lo, mut hi) = ([255; 3], [0; 3]);
    for pixel in image.pixels() {
        for i in 0..3 {
            lo[i] = lo[i].min(pixel[i]);
            hi[i] = hi[i].max(pixel[i]);
        }
    }
    [lo, hi]
}

const FEATURES: [&str; 6] = [
    "desktop.wallpaper",
    "bigpicture.background",
    "desktop.hero.backdrop",
    "desktop.hero.blur_px",
    "desktop.hero.dim",
    "desktop.hero.fit",
];

fn valid_fit(value: &str) -> bool {
    matches!(value, "cover" | "contain" | "fill" | "stretch")
}

fn supported(spec: &crate::WallpaperSpec) -> bool {
    use crate::WallpaperSpec::*;
    let levels = |blur: &Option<f32>, dim: &Option<f32>| {
        blur.is_none_or(|v| (0.0..=64.0).contains(&v))
            && dim.is_none_or(|v| (0.0..=0.95).contains(&v))
    };
    match spec {
        Solid { color } => color.as_ref().is_none_or(|s| parse_hex_rgba(s).is_ok()),
        Gradient { angle, stops } => {
            *angle <= 360
                && (2..=8).contains(&stops.len())
                && stops.iter().all(|c| parse_hex_rgba(c).is_ok())
        }
        Image {
            fit,
            blur_px,
            dim,
            opacity,
            path,
        } => {
            levels(blur_px, dim)
                && opacity.is_none_or(|v| (0.0..=1.0).contains(&v))
                && fit.as_deref().is_none_or(valid_fit)
                && irori_core_io::archive_guard::relative_entry_path(Path::new(path)).is_some()
        }
        GameArt { blur_px, dim } => levels(blur_px, dim),
    }
}

fn fields(m: &crate::PackManifest) -> [Option<bool>; 6] {
    let desktop = m.desktop.as_ref();
    let h = desktop.and_then(|d| d.hero.as_ref());
    let mode = h
        .and_then(|h| h.backdrop.as_deref())
        .or_else(|| desktop?.layout.as_ref()?.hero_backdrop.as_deref());
    [
        desktop.and_then(|d| d.wallpaper.as_ref()).map(supported),
        m.bigpicture
            .as_ref()
            .and_then(|b| b.background.as_ref())
            .map(supported),
        mode.map(|s| matches!(s, "none" | "off" | "solid" | "game_art" | "blurred" | "art")),
        h.and_then(|h| h.blur_px).map(|v| (0.0..=64.0).contains(&v)),
        h.and_then(|h| h.dim).map(|v| (0.0..=0.95).contains(&v)),
        h.and_then(|h| h.fit.as_deref()).map(valid_fit),
    ]
}

pub(crate) fn requirement(m: &crate::PackManifest, key: &str) -> Option<bool> {
    let i = FEATURES.iter().position(|&f| f == key)?;
    Some(fields(m)[i] == Some(true))
}

pub(crate) fn diagnose(m: &crate::PackManifest, out: &mut Vec<crate::PackDiagnostic>) {
    for (key, ok) in FEATURES.into_iter().zip(fields(m)) {
        if ok == Some(false) {
            out.push(crate::PackDiagnostic{
                field_path:key.into(),code:"media.unsupported".into(),
                severity:crate::DiagnosticSeverity::Warning,
                message:format!("Unsupported value for {key}. Check the media ranges and fit modes in EXTENSIONS.md."),
                contrast:None,fix:None
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gradients_include_middle_stops_and_follow_orientation() {
        let colors = ["#000000", "#00ff00", "#0011ff"].map(String::from);
        let g = gradient(&colors, 180).unwrap();
        assert_eq!(g.get_pixel(96, 0).0, [0, 0, 0, 255]);
        assert!(g.get_pixel(96, 96)[1] > 250);
        assert_eq!(g.get_pixel(96, 191).0, [0, 17, 255, 255]);
        assert!(gradient(&colors, 361).is_err());
        assert!(gradient(&colors[..1], 90).is_err());
        let g = gradient(&colors, 90).unwrap();
        assert_eq!(g.get_pixel(191, 96)[2], 255);
    }

    #[test]
    fn wallpaper_rejects_missing_invalid_or_linked_files_and_bounds_work() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(picture(dir, "../test.png", 0.).is_err());
        assert!(picture(dir, "missing.png", 0.).is_err());
        std::fs::write(dir.join("bad.png"), "bad").unwrap();
        assert!(picture(dir, "bad.png", 1.).is_err());
        let path = dir.join("ok.png");
        RgbaImage::from_pixel(2000, 4, Rgba([255, 0, 7, 255]))
            .save(&path)
            .unwrap();
        let sharp = picture(dir, "ok.png", 0.).unwrap();
        assert_eq!(sharp.width(), 1600);
        assert_eq!(bounds(&sharp), [[255, 0, 7]; 2]);
        assert_eq!(picture(dir, "ok.png", 64.).unwrap().width(), 640);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir, dir.join("link")).unwrap();
            assert!(picture(dir, "link/ok.png", 0.).is_err());
        }
    }

    #[test]
    fn essential_media_must_have_supported_values() {
        let mut m: crate::PackManifest = serde_json::from_value(serde_json::json!({
            "id":"example.media","name":"Media","version":"1.0.0","manifest_version":2,
            "desktop":{"hero":{"fit":"contain"},"wallpaper":{"kind":"solid","color":"#172f48"}},
            "requires_features":["desktop.hero.fit","desktop.wallpaper"]
        }))
        .unwrap();
        crate::layout::check_requirements(&m).unwrap();
        m.desktop.as_mut().unwrap().hero.as_mut().unwrap().fit = Some("panorama".into());
        assert!(crate::layout::check_requirements(&m).is_err());
        let mut out = vec![];
        diagnose(&m, &mut out);
        assert_eq!(out[0].field_path, "desktop.hero.fit");
    }
}
