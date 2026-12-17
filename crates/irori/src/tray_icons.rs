//! Cross-platform 24x24 icon rasterizer for the system tray context menu.
//!
//! Renders Irori's own bundled Lucide SVGs (matching Light/Dark theme) and
//! rounded-square thumbnails of each recent game's cached local artwork, so
//! Linux (`ksni` DBusMenu `icon_data`) and Windows/macOS (`tray-icon` / `muda`
//! `IconMenuItem`) never fall back to inconsistent OS theme icons.

use std::path::Path;
use std::sync::OnceLock;

use gpui_kit::AssetSource as _;
use gpui_kit::assets::IconName;
use image::GenericImageView as _;
use image::imageops::FilterType;

use crate::icons::IroriAssets;

/// Pixel size of tray menu item icons (24x24 scales crisply at 1x and 2x DPI).
pub const TRAY_MENU_ICON_SIZE: u32 = 24;
const ICON_PIXELS: usize = (TRAY_MENU_ICON_SIZE * TRAY_MENU_ICON_SIZE) as usize;
const ICON_CORNER_RADIUS: f32 = 5.0;

/// Precomputed rounded-square SDF coverage mask for the 24x24 tray menu icon.
fn rounded_mask() -> &'static [f32; ICON_PIXELS] {
    static MASK: OnceLock<[f32; ICON_PIXELS]> = OnceLock::new();
    MASK.get_or_init(|| {
        let mut table = [0.0f32; ICON_PIXELS];
        let size = TRAY_MENU_ICON_SIZE;
        for y in 0..size {
            for x in 0..size {
                let ix = (y * size + x) as usize;
                table[ix] = rounded_rect_coverage(
                    x as f32 + 0.5,
                    y as f32 + 0.5,
                    size as f32,
                    size as f32,
                    ICON_CORNER_RADIUS,
                );
            }
        }
        table
    })
}

/// Pre-encoded 24x24 icon bitmap ready for `ksni` (PNG on Linux) or `muda`
/// (straight RGBA on Windows/macOS).
#[derive(Clone, Debug, Default)]
pub struct TrayIconBitmap {
    /// Straight (unpremultiplied) RGBA bytes (`24 * 24 * 4`).
    #[cfg(not(target_os = "linux"))]
    pub rgba: Vec<u8>,
    /// Encoded PNG bytes for DBusMenu `icon_data`.
    #[cfg(target_os = "linux")]
    pub png: Vec<u8>,
}

/// Theme-matched Lucide icons for the static tray menu items and game fallback.
#[derive(Clone, Debug, Default)]
pub struct TrayMenuIcons {
    pub library: TrayIconBitmap,
    pub settings: TrayIconBitmap,
    pub big_picture: TrayIconBitmap,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub save_clip: TrayIconBitmap,
    pub favorites: TrayIconBitmap,
    pub exit: TrayIconBitmap,
    pub game_fallback: TrayIconBitmap,
}

impl TrayMenuIcons {
    /// Rasterize all static menu icons for either a dark or light menu surface,
    /// reusing one scratch pixmap, SVG parser options, and string buffer.
    pub fn for_theme(dark: bool) -> Self {
        let (ink, accent, heart, danger, badge_bg) = if dark {
            (
                "#e4e8f0",
                "#f87171",
                "#f2555a",
                "#f87171",
                [255, 255, 255, 22],
            )
        } else {
            ("#1f2937", "#dc2626", "#d92d3a", "#dc2626", [15, 23, 42, 18])
        };
        let Some(mut pixmap) =
            resvg::tiny_skia::Pixmap::new(TRAY_MENU_ICON_SIZE, TRAY_MENU_ICON_SIZE)
        else {
            return Self::default();
        };
        let usvg_opts = resvg::usvg::Options::default();
        let mut svg_buf = String::with_capacity(1024);
        Self {
            library: render_lucide(
                IconName::LibraryBig,
                ink,
                None,
                &mut pixmap,
                &usvg_opts,
                &mut svg_buf,
            ),
            settings: render_lucide(
                IconName::Settings,
                ink,
                None,
                &mut pixmap,
                &usvg_opts,
                &mut svg_buf,
            ),
            big_picture: render_lucide(
                IconName::Gamepad2,
                ink,
                None,
                &mut pixmap,
                &usvg_opts,
                &mut svg_buf,
            ),
            save_clip: render_lucide(
                IconName::Clapperboard,
                accent,
                None,
                &mut pixmap,
                &usvg_opts,
                &mut svg_buf,
            ),
            favorites: render_lucide(
                IconName::Heart,
                heart,
                None,
                &mut pixmap,
                &usvg_opts,
                &mut svg_buf,
            ),
            exit: render_lucide(
                IconName::LogOut,
                danger,
                None,
                &mut pixmap,
                &usvg_opts,
                &mut svg_buf,
            ),
            game_fallback: render_lucide(
                IconName::Gamepad2,
                ink,
                Some(badge_bg),
                &mut pixmap,
                &usvg_opts,
                &mut svg_buf,
            ),
        }
    }
}

/// Convert a premultiplied `tiny_skia::Pixmap` into the platform's tray format.
fn bitmap_from_pixmap(pixmap: &resvg::tiny_skia::Pixmap) -> TrayIconBitmap {
    #[cfg(not(target_os = "linux"))]
    {
        let mut rgba = Vec::with_capacity(pixmap.data().len());
        for pixel in pixmap.pixels() {
            let c = pixel.demultiply();
            rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        TrayIconBitmap { rgba }
    }
    #[cfg(target_os = "linux")]
    {
        let png = pixmap.encode_png().unwrap_or_default();
        TrayIconBitmap { png }
    }
}

/// Replace `currentColor` with `stroke_hex` into `out` without allocating a new
/// `String` per icon.
fn recolor_svg(svg: &str, stroke_hex: &str, out: &mut String) {
    out.clear();
    let mut rest = svg;
    while let Some(pos) = rest.find("currentColor") {
        if let Some(prefix) = rest.get(..pos) {
            out.push_str(prefix);
        }
        out.push_str(stroke_hex);
        rest = rest.get(pos + "currentColor".len()..).unwrap_or("");
    }
    out.push_str(rest);
}

/// Rasterize one bundled Lucide `IconName` into a crisp 24x24 bitmap using
/// caller-owned scratch buffers.
fn render_lucide(
    icon: IconName,
    stroke_hex: &str,
    badge_bg: Option<[u8; 4]>,
    pixmap: &mut resvg::tiny_skia::Pixmap,
    usvg_opts: &resvg::usvg::Options<'_>,
    svg_buf: &mut String,
) -> TrayIconBitmap {
    let size = TRAY_MENU_ICON_SIZE;
    pixmap.fill(resvg::tiny_skia::Color::TRANSPARENT);
    if let Some([r, g, b, a]) = badge_bg {
        fill_rounded_rect(pixmap, [r, g, b, a]);
    }
    let path = icon.path();
    let Ok(Some(raw)) = IroriAssets.load(path.as_ref()) else {
        return bitmap_from_pixmap(pixmap);
    };
    let Ok(svg) = std::str::from_utf8(raw.as_ref()) else {
        return bitmap_from_pixmap(pixmap);
    };
    recolor_svg(svg, stroke_hex, svg_buf);
    let Ok(tree) = resvg::usvg::Tree::from_str(svg_buf, usvg_opts) else {
        return bitmap_from_pixmap(pixmap);
    };
    let inset = if badge_bg.is_some() { 4.0 } else { 2.5 };
    let inner = size as f32 - inset * 2.0;
    let sx = inner / tree.size().width().max(1.0);
    let sy = inner / tree.size().height().max(1.0);
    let transform = resvg::tiny_skia::Transform::from_scale(sx, sy).post_translate(inset, inset);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    bitmap_from_pixmap(pixmap)
}

/// Fill `pixmap` with an anti-aliased rounded rectangle of straight RGBA `color`.
fn fill_rounded_rect(pixmap: &mut resvg::tiny_skia::Pixmap, color: [u8; 4]) {
    let mask = rounded_mask();
    let data = pixmap.data_mut();
    let [r, g, b, base_a] = color;
    for (pixel_ix, &cov) in mask.iter().enumerate() {
        if cov <= 0.0 {
            continue;
        }
        let a = ((base_a as f32) * cov).round().clamp(0.0, 255.0) as u8;
        let af = a as f32 / 255.0;
        let ix = pixel_ix * 4;
        if let Some(px) = data.get_mut(ix..ix + 4) {
            px[0] = (r as f32 * af).round() as u8;
            px[1] = (g as f32 * af).round() as u8;
            px[2] = (b as f32 * af).round() as u8;
            px[3] = a;
        }
    }
}

/// Signed-distance anti-aliased coverage in `[0, 1]` for a rounded rectangle.
fn rounded_rect_coverage(px: f32, py: f32, w: f32, h: f32, radius: f32) -> f32 {
    let half_w = w * 0.5;
    let half_h = h * 0.5;
    let qx = (px - half_w).abs() - (half_w - radius);
    let qy = (py - half_h).abs() - (half_h - radius);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    let dist = outside + inside - radius;
    (0.5 - dist).clamp(0.0, 1.0)
}

/// Decode a game's local art file into a center-cropped, rounded 24x24 tray icon.
/// Uses content-based format sniffing so extensionless cached art files under
/// `images/orig/<hash>` decode cleanly, with SVG fallback via `resvg`.
/// Strictly read-only and offline; returns `None` when unreadable.
pub fn render_game_icon(path: &Path) -> Option<TrayIconBitmap> {
    if let Ok(reader) = image::ImageReader::open(path)
        && let Ok(guessed) = reader.with_guessed_format()
        && let Ok(decoded) = guessed.decode()
    {
        return render_dynamic_icon(&decoded);
    }
    let bytes = std::fs::read(path).ok()?;
    render_svg_game_icon(&bytes)
}

/// Decode in-memory image bytes (e.g. an icon extracted from a Windows `.exe`)
/// into a center-cropped, rounded 24x24 tray icon.
pub fn render_game_icon_bytes(bytes: &[u8]) -> Option<TrayIconBitmap> {
    if let Ok(decoded) = image::load_from_memory(bytes) {
        return render_dynamic_icon(&decoded);
    }
    render_svg_game_icon(bytes)
}

fn render_svg_game_icon(bytes: &[u8]) -> Option<TrayIconBitmap> {
    let tree = resvg::usvg::Tree::from_data(bytes, &Default::default()).ok()?;
    let size = TRAY_MENU_ICON_SIZE;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let sx = size as f32 / tree.size().width().max(1.0);
    let sy = size as f32 / tree.size().height().max(1.0);
    let scale = sx.min(sy);
    let tx = (size as f32 - tree.size().width() * scale) * 0.5;
    let ty = (size as f32 - tree.size().height() * scale) * 0.5;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(bitmap_from_pixmap(&pixmap))
}

/// Center-crop and downscale `img` directly from its decoded buffer via a
/// zero-copy `SubImage` view, avoiding full-resolution `into_rgba8()` and
/// cropped-image clones (an 8+ MB peak hotspot on 1080p covers).
fn render_dynamic_icon(img: &image::DynamicImage) -> Option<TrayIconBitmap> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let cropped = image::imageops::crop_imm(img, x0, y0, side, side);
    let size = TRAY_MENU_ICON_SIZE;
    let resized = image::imageops::resize(&*cropped, size, size, FilterType::Triangle);
    let mask = rounded_mask();

    #[cfg(target_os = "linux")]
    {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
        let dst = pixmap.data_mut();
        for y in 0..size {
            for x in 0..size {
                let p = resized.get_pixel(x, y).0;
                let pixel_ix = (y * size + x) as usize;
                let cov = mask.get(pixel_ix).copied().unwrap_or(0.0);
                let a = ((p[3] as f32) * cov).round().clamp(0.0, 255.0) as u8;
                let af = a as f32 / 255.0;
                let ix = pixel_ix * 4;
                if let Some(px) = dst.get_mut(ix..ix + 4) {
                    px[0] = (p[0] as f32 * af).round() as u8;
                    px[1] = (p[1] as f32 * af).round() as u8;
                    px[2] = (p[2] as f32 * af).round() as u8;
                    px[3] = a;
                }
            }
        }
        let png = pixmap.encode_png().ok()?;
        Some(TrayIconBitmap { png })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut rgba = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let p = resized.get_pixel(x, y).0;
                let pixel_ix = (y * size + x) as usize;
                let cov = mask.get(pixel_ix).copied().unwrap_or(0.0);
                let a = ((p[3] as f32) * cov).round().clamp(0.0, 255.0) as u8;
                rgba.extend_from_slice(&[p[0], p[1], p[2], a]);
            }
        }
        Some(TrayIconBitmap { rgba })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Extract straight RGBA bytes from the platform's encoded `TrayIconBitmap`
    /// so pixel-level assertions run uniformly on every OS.
    fn decode_rgba(bitmap: &TrayIconBitmap) -> Vec<u8> {
        #[cfg(target_os = "linux")]
        {
            assert!(
                bitmap.png.starts_with(b"\x89PNG\r\n\x1a\n"),
                "expected PNG header"
            );
            let pixmap =
                resvg::tiny_skia::Pixmap::decode_png(&bitmap.png).expect("tray icon PNG decodes");
            assert_eq!(
                (pixmap.width(), pixmap.height()),
                (TRAY_MENU_ICON_SIZE, TRAY_MENU_ICON_SIZE)
            );
            let mut rgba = Vec::with_capacity(pixmap.data().len());
            for pixel in pixmap.pixels() {
                let c = pixel.demultiply();
                rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
            }
            rgba
        }
        #[cfg(not(target_os = "linux"))]
        {
            bitmap.rgba.clone()
        }
    }

    #[test]
    fn lucide_tray_icons_render_valid_platform_bitmaps_in_both_themes() {
        let expected_len = (TRAY_MENU_ICON_SIZE * TRAY_MENU_ICON_SIZE * 4) as usize;
        for dark in [true, false] {
            let set = TrayMenuIcons::for_theme(dark);
            for icon in [
                &set.library,
                &set.settings,
                &set.big_picture,
                &set.save_clip,
                &set.favorites,
                &set.exit,
                &set.game_fallback,
            ] {
                let rgba = decode_rgba(icon);
                assert_eq!(rgba.len(), expected_len);
                assert!(
                    rgba.as_chunks::<4>().0.iter().any(|&[_, _, _, a]| a > 0),
                    "icon must have visible pixels"
                );
            }
        }
    }

    #[test]
    fn game_icon_center_crops_and_rounds_corners() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cover.png");
        let mut img = image::RgbaImage::new(60, 40);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([220, 120, 40, 255]);
        }
        img.save(&path).unwrap();

        let bitmap = render_game_icon(&path).expect("game icon renders");
        let rgba = decode_rgba(&bitmap);
        assert_eq!(
            rgba.len(),
            (TRAY_MENU_ICON_SIZE * TRAY_MENU_ICON_SIZE * 4) as usize
        );
        // Top-left corner is masked out by the rounded-square SDF.
        assert_eq!(rgba[3], 0);
        // Center pixel stays opaque with the source color.
        let center = ((TRAY_MENU_ICON_SIZE / 2) * TRAY_MENU_ICON_SIZE + (TRAY_MENU_ICON_SIZE / 2))
            as usize
            * 4;
        assert_eq!(&rgba[center..center + 4], &[220, 120, 40, 255]);
    }

    #[test]
    fn extensionless_cached_art_file_decodes_via_format_sniffing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("8f9a0b1c2d3e4f5a");
        let mut img = image::RgbaImage::new(32, 32);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([180, 30, 30, 255]);
        }
        img.save_with_format(&path, image::ImageFormat::Png)
            .unwrap();

        let bitmap = render_game_icon(&path).expect("extensionless cached art decodes");
        let rgba = decode_rgba(&bitmap);
        let center = ((TRAY_MENU_ICON_SIZE / 2) * TRAY_MENU_ICON_SIZE + (TRAY_MENU_ICON_SIZE / 2))
            as usize
            * 4;
        assert_eq!(&rgba[center..center + 4], &[180, 30, 30, 255]);
    }
}
