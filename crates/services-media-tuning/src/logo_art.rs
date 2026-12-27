//! Alpha-trimmed game logo caching, tone classification, and resolution off
//! the UI thread.

use std::future::Future;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result, bail};
use image::{DynamicImage, GenericImageView as _, ImageFormat, ImageReader, RgbaImage};
use irori_core::Paths;
use irori_services::art_cache::paths::{aspect_of, digest};
use irori_services::art_cache::pipeline;

const MAX_LOGO_BYTES: usize = 32 * 1024 * 1024;
const MAX_LOGO_DIM: u32 = 8192;
const MAX_LOGO_PIXELS: u64 = 32 * 1024 * 1024;

static LOGO_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn write_atomic_file(out: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let seq = LOGO_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut name = out
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(format!(".{}.{seq}.tmp", std::process::id()));
    let tmp = out.with_file_name(name);
    let res = write(&tmp).and_then(|()| std::fs::rename(&tmp, out).map_err(anyhow::Error::from));
    if res.is_err()
        && let Err(err) = std::fs::remove_file(&tmp)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!("removing temporary logo file {}: {err}", tmp.display());
    }
    res
}

/// Dominant perceptual lightness of opaque logo pixels, used by UI surfaces to
/// apply an adaptive contrast scrim or halo when a logo clashes with its theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogoTone {
    /// Predominantly dark ink (e.g. black wordmarks): needs a light halo on dark themes.
    Dark,
    /// Predominantly bright ink (e.g. white wordmarks): needs a dark scrim on light themes.
    Light,
    /// Balanced or colorful ink with internal mid-tone contrast.
    Mixed,
}

impl LogoTone {
    fn as_tag(self) -> &'static str {
        match self {
            LogoTone::Dark => "d",
            LogoTone::Light => "l",
            LogoTone::Mixed => "m",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        match tag.trim() {
            "d" => Some(LogoTone::Dark),
            "l" => Some(LogoTone::Light),
            "m" => Some(LogoTone::Mixed),
            _ => None,
        }
    }
}

/// Classify a decoded RGBA logo's opaque pixels into [`LogoTone`].
pub fn classify_logo_tone(img: &RgbaImage) -> LogoTone {
    let mut weight_sum = 0.0_f64;
    let mut luma_sum = 0.0_f64;
    let mut dark_weight = 0.0_f64;
    let mut light_weight = 0.0_f64;

    for px in img.pixels() {
        let alpha = px.0[3];
        if alpha < 48 {
            continue;
        }
        let w = f64::from(alpha) / 255.0;
        let luma = (0.2126 * f64::from(px.0[0])
            + 0.7152 * f64::from(px.0[1])
            + 0.0722 * f64::from(px.0[2]))
            / 255.0;
        weight_sum += w;
        luma_sum += luma * w;
        if luma < 0.30 {
            dark_weight += w;
        } else if luma > 0.70 {
            light_weight += w;
        }
    }

    if weight_sum <= 0.0 {
        return LogoTone::Mixed;
    }
    let mean = luma_sum / weight_sum;
    let dark_share = dark_weight / weight_sum;
    let light_share = light_weight / weight_sum;
    if mean < 0.34 || (dark_share > 0.65 && mean < 0.45) {
        LogoTone::Dark
    } else if mean > 0.62 || (light_share > 0.58 && mean > 0.52) {
        LogoTone::Light
    } else {
        LogoTone::Mixed
    }
}

/// Disk cache path for an alpha-trimmed logo at `width`.
pub fn logo_thumb_path(url: &str, width: u32) -> PathBuf {
    Paths::get()
        .images_dir()
        .join("thumbs")
        .join(format!("{}-logo-{width}.png", digest(url)))
}

/// Sidecar path storing the cached [`LogoTone`] classification for `url`.
pub fn logo_tone_path(url: &str) -> PathBuf {
    Paths::get()
        .images_dir()
        .join("thumbs")
        .join(format!("{}-logo.tone", digest(url)))
}

/// Persisted aspect-index key for a trimmed logo URL.
pub fn logo_aspect_key(url: &str) -> String {
    format!("logo:{}", digest(url))
}

/// Remove cached trimmed logo files and tone sidecars for `urls`.
pub fn forget_logo_files(urls: &[String]) {
    for url in urls {
        for width in irori_services::art_cache::paths::BUCKETS {
            let path = logo_thumb_path(url, width);
            if path.is_file()
                && let Err(err) = std::fs::remove_file(&path)
            {
                tracing::debug!(?err, path = %path.display(), "could not remove cached logo");
            }
        }
        let tone = logo_tone_path(url);
        if tone.is_file()
            && let Err(err) = std::fs::remove_file(&tone)
        {
            tracing::debug!(?err, path = %tone.display(), "could not remove logo tone");
        }
    }
}

/// Tight `(min_x, min_y, width, height)` bounding box of pixels with `alpha > min_alpha`.
fn visible_bounds_alpha(img: &RgbaImage, min_alpha: u8) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for (x, y, px) in img.enumerate_pixels() {
        if px.0[3] > min_alpha {
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    found.then(|| (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

fn read_or_compute_tone(png_path: &Path, tone_path: &Path) -> LogoTone {
    if let Ok(tag) = std::fs::read_to_string(tone_path)
        && let Some(tone) = LogoTone::from_tag(&tag)
    {
        return tone;
    }
    let tone = image::open(png_path)
        .map(|decoded| classify_logo_tone(&decoded.to_rgba8()))
        .unwrap_or(LogoTone::Mixed);
    if let Some(dir) = tone_path.parent()
        && let Err(err) = std::fs::create_dir_all(dir)
    {
        tracing::debug!(?err, "could not create logo tone directory");
    }
    if let Err(err) = std::fs::write(tone_path, tone.as_tag()) {
        tracing::debug!(?err, "could not persist logo tone");
    }
    tone
}

/// Read `source`, trim empty transparent margins (keeping a 2px margin so
/// antialiased edges stay intact), scale to fit `width`, write atomically as
/// PNG to `out`, and return `(width, height, tone)`. Blocking.
pub fn write_trimmed_logo_with_tone(
    source: &Path,
    width: u32,
    out: &Path,
    tone_out: Option<&Path>,
) -> Result<(u32, u32, LogoTone)> {
    let meta = std::fs::metadata(source)
        .with_context(|| format!("reading metadata for {}", source.display()))?;
    if meta.len() == 0 || meta.len() > MAX_LOGO_BYTES as u64 {
        bail!("logo image file size is out of bounds");
    }
    let bytes = std::fs::read(source)
        .with_context(|| format!("reading logo source {}", source.display()))?;
    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .context("could not sniff logo image format")?;
    let (w, h) = reader
        .into_dimensions()
        .context("could not read logo dimensions")?;
    if w == 0
        || h == 0
        || w > MAX_LOGO_DIM
        || h > MAX_LOGO_DIM
        || u64::from(w).saturating_mul(u64::from(h)) > MAX_LOGO_PIXELS
    {
        bail!("logo image dimensions are out of bounds");
    }
    let decoded = image::load_from_memory(&bytes).context("could not decode logo image")?;
    let trimmed = if decoded.color().has_alpha() {
        let rgba = decoded.to_rgba8();
        if let Some((min_x, min_y, crop_w, crop_h)) = visible_bounds_alpha(&rgba, 4) {
            let pad = 2u32;
            let x0 = min_x.saturating_sub(pad);
            let y0 = min_y.saturating_sub(pad);
            let x1 = (min_x + crop_w + pad).min(rgba.width());
            let y1 = (min_y + crop_h + pad).min(rgba.height());
            DynamicImage::ImageRgba8(
                image::imageops::crop_imm(&rgba, x0, y0, x1 - x0, y1 - y0).to_image(),
            )
        } else {
            DynamicImage::ImageRgba8(rgba)
        }
    } else {
        decoded
    };
    let max_h = width.saturating_mul(2);
    let (tw, th) = trimmed.dimensions();
    let final_img = if tw > width || th > max_h {
        trimmed.resize(width, max_h, image::imageops::FilterType::CatmullRom)
    } else {
        trimmed
    };
    let tone = classify_logo_tone(&final_img.to_rgba8());
    let (out_w, out_h) = final_img.dimensions();
    write_atomic_file(out, |tmp| {
        Ok(final_img.save_with_format(tmp, ImageFormat::Png)?)
    })?;
    if let Some(tp) = tone_out
        && let Err(err) = write_atomic_file(tp, |tmp| Ok(std::fs::write(tmp, tone.as_tag())?))
    {
        tracing::debug!(?err, "could not persist logo tone sidecar");
    }
    Ok((out_w, out_h, tone))
}

/// Read `source`, trim empty transparent margins (keeping a 2px margin so
/// antialiased edges stay intact), scale to fit `width`, write atomically as
/// PNG to `out`, and return the final `(width, height)` dimensions. Blocking.
pub fn write_trimmed_logo(source: &Path, width: u32, out: &Path) -> Result<(u32, u32)> {
    let (w, h, _) = write_trimmed_logo_with_tone(source, width, out, None)?;
    Ok((w, h))
}

/// Resolve an alpha-trimmed logo and its [`LogoTone`] at `width` off the UI thread.
///
/// Probes the disk cache first; when `allow_fetch` is `false` and the trimmed
/// PNG is not cached yet, returns `Ok(None)` without starting a download.
/// On a cache miss, decodes directly from the original under `pipeline::DECODES`
/// without creating an unused intermediate `<digest>-<width>.png` thumbnail.
pub async fn resolve_logo<F, Fut, G>(
    url: &str,
    width: u32,
    allow_fetch: bool,
    acquire_download: F,
) -> Result<Option<(PathBuf, Option<f32>, LogoTone)>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    let out = logo_thumb_path(url, width);
    let tone_path = logo_tone_path(url);
    let probe = out.clone();
    let probe_tone = tone_path.clone();
    if let Some((dims, tone)) = irori_core::task::spawn_blocking(move || {
        probe.is_file().then(|| {
            let dims = image::image_dimensions(&probe).ok();
            let tone = read_or_compute_tone(&probe, &probe_tone);
            (dims, tone)
        })
    })
    .await?
    {
        return Ok(Some((out, dims.and_then(|(w, h)| aspect_of(w, h)), tone)));
    }
    if !allow_fetch {
        return Ok(None);
    }
    let source = pipeline::original(url, acquire_download).await?;
    let _decode = pipeline::DECODES.clone().acquire_owned().await?;
    let dest = out.clone();
    let dest_tone = tone_path;
    let (w, h, tone) = irori_core::task::spawn_blocking(move || {
        write_trimmed_logo_with_tone(&source, width, &dest, Some(&dest_tone))
    })
    .await??;
    Ok(Some((out, aspect_of(w, h), tone)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn write_trimmed_logo_crops_transparent_padding_and_keeps_margin() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("padded-logo.png");
        let out = tmp.path().join("trimmed-logo.png");
        let mut canvas = RgbaImage::from_pixel(400, 200, Rgba([0, 0, 0, 0]));
        // Low-alpha dust that should be ignored (<= 4).
        canvas.put_pixel(10, 10, Rgba([255, 255, 255, 3]));
        for y in 80..120 {
            for x in 150..250 {
                canvas.put_pixel(x, y, Rgba([240, 200, 90, 255]));
            }
        }
        let mut png = Vec::new();
        DynamicImage::ImageRgba8(canvas)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        std::fs::write(&src, png).unwrap();
        let dims = write_trimmed_logo(&src, 512, &out).unwrap();
        assert_eq!(dims, (104, 44));
        assert!(out.is_file());
    }

    #[test]
    fn classify_logo_tone_distinguishes_dark_light_and_mixed_logos() {
        let white_on_clear = RgbaImage::from_fn(40, 20, |x, _| {
            if (10..30).contains(&x) {
                Rgba([248, 248, 250, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        assert_eq!(classify_logo_tone(&white_on_clear), LogoTone::Light);

        let dark_on_clear = RgbaImage::from_fn(40, 20, |x, _| {
            if (10..30).contains(&x) {
                Rgba([18, 20, 26, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        assert_eq!(classify_logo_tone(&dark_on_clear), LogoTone::Dark);

        let mixed = RgbaImage::from_fn(40, 20, |x, _| {
            if x < 20 {
                Rgba([20, 20, 20, 255])
            } else {
                Rgba([240, 240, 240, 255])
            }
        });
        assert_eq!(classify_logo_tone(&mixed), LogoTone::Mixed);

        let empty = RgbaImage::from_pixel(16, 16, Rgba([255, 255, 255, 0]));
        assert_eq!(classify_logo_tone(&empty), LogoTone::Mixed);
    }

    #[tokio::test]
    async fn resolve_logo_trims_directly_from_original_without_duplicate_thumb_png() {
        use irori_depot::test_server::{Resp, TestServer};
        use std::sync::OnceLock;

        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        let _ = ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        });

        let mut canvas = RgbaImage::from_pixel(300, 150, Rgba([0, 0, 0, 0]));
        for y in 50..100 {
            for x in 100..200 {
                canvas.put_pixel(x, y, Rgba([245, 245, 250, 255]));
            }
        }
        let mut png = Vec::new();
        DynamicImage::ImageRgba8(canvas)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        let body = png.clone();
        let server = TestServer::start(move |req| match req.path.as_str() {
            "/logo.png" => Resp {
                status: 200,
                body: body.clone(),
                headers: vec![("Content-Type".into(), "image/png".into())],
                ..Default::default()
            },
            _ => Resp::status(404),
        });
        let url = server.url("/logo.png");
        let width = 480;
        let resolved = resolve_logo(&url, width, true, || async { Ok(()) })
            .await
            .expect("resolve logo")
            .expect("logo produced");
        assert_eq!(resolved.0, logo_thumb_path(&url, width));
        assert!(resolved.0.is_file());
        assert_eq!(resolved.2, LogoTone::Light);
        assert!(logo_tone_path(&url).is_file());
        assert!(
            !irori_services::art_cache::paths::thumb_path(&url, width, true).exists(),
            "resolve_logo must not leave an unused intermediate <digest>-<width>.png behind"
        );
        assert_eq!(server.requests().len(), 1);

        // Second call serves directly from disk cache with zero network requests.
        let cached = resolve_logo(&url, width, false, || async {
            anyhow::Result::<()>::Err(anyhow::anyhow!("unexpected download on cache hit"))
        })
        .await
        .expect("cached resolve")
        .expect("cached logo");
        assert_eq!(cached.0, resolved.0);
        assert_eq!(server.requests().len(), 1);
    }
}
