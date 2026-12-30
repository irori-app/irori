//! User-picked media is validated off the UI thread. A theme cannot name
//! a local file. Only the generated key travels with the panel.
use anyhow::{Result, ensure};
use image::{AnimationDecoder, ImageFormat, ImageReader};
use std::{
    hash::{Hash, Hasher},
    io::Cursor,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    crate::host::Paths::get().data.join("widget-art")
}
fn key_valid(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|c| c.is_ascii_hexdigit())
}
pub(super) fn path(key: &str, moving: bool) -> Option<PathBuf> {
    key_valid(key).then(|| root().join(format!("{key}.{}", if moving { "art" } else { "png" })))
}
fn validate(bytes: &[u8]) -> Result<image::DynamicImage> {
    let f = image::guess_format(bytes)?;
    ensure!(
        matches!(
            f,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif
        ),
        "PNG / JPEG / WebP / GIF"
    );
    let (w, h) = ImageReader::with_format(Cursor::new(bytes), f).into_dimensions()?;
    let area = u64::from(w) * u64::from(h);
    ensure!(w.max(h) <= 4096 && area <= 4194304, "≤ 4 Mpx");
    let frames = match f {
        ImageFormat::Gif => {
            Some(image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?.into_frames())
        }
        ImageFormat::WebP => {
            let d = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?;
            if d.has_animation() {
                Some(d.into_frames())
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some(frames) = frames {
        for (i, item) in frames.enumerate() {
            ensure!(
                i < 120 && area * (i as u64 + 1) <= 6291456,
                "≤ 120 frames / 6 Mpx"
            );
            item?;
        }
    }
    Ok(image::load_from_memory_with_format(bytes, f)?)
}
pub(super) fn import(file: &Path) -> Result<String> {
    let bytes = irori_packs::validate::read_bounded_no_symlink(file, 8 * 1024 * 1024)?;
    let first = validate(&bytes)?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hash);
    let key = format!("{:016x}", hash.finish());
    let mut still = Cursor::new(Vec::new());
    first
        .thumbnail(1600, 1600)
        .write_to(&mut still, ImageFormat::Png)?;
    irori_packs::validate::save_widget_art(&key, still.get_ref(), &bytes)?;
    Ok(key)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_are_not_paths() {
        for bad in [
            "",
            "a",
            "../0000000000000",
            "file://localhost",
            "0123456789abcdex",
        ] {
            assert!(!key_valid(bad));
        }
        assert!(key_valid("1234567890abcdef"));
    }
    #[test]
    fn raster_only() {
        assert!(validate(b"<svg/>").is_err());
        for f in [
            ImageFormat::Gif,
            ImageFormat::WebP,
            ImageFormat::Png,
            ImageFormat::Jpeg,
        ] {
            let mut file = Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(8, 8)
                .write_to(&mut file, f)
                .unwrap();
            assert_eq!(validate(file.get_ref()).unwrap().width(), 8);
        }
    }

    #[test]
    fn animated_import_caps_and_corrupt_input() {
        fn gif(n: u8) -> Vec<u8> {
            let mut bytes = vec![];
            {
                let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
                for i in 0..n {
                    let pixels = image::RgbaImage::from_pixel(3, 3, image::Rgba([i, 128, 44, 255]));
                    encoder.encode_frame(image::Frame::new(pixels)).unwrap();
                }
            }
            bytes
        }
        assert!(validate(&gif(2)).is_ok());
        assert!(validate(&gif(120)).is_ok());
        assert!(validate(&gif(121)).is_err());
        assert!(validate(b"GIF89a!").is_err());
    }
}
