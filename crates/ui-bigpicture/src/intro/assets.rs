//! Pre-decoded GPU textures for the Big Picture startup splash (pixel-art
//! bonfire PNG frames and smooth radial hearth glow/flash gradients).

use std::sync::Arc;

use gpui_kit::{Image, ImageFormat, RenderImage};

use super::{FIRE_FPS, FULL_DURATION, IMPACT_T};

const WORDMARK_SVG: &str = include_str!("../../../../assets/brand/irori-wordmark.svg");
pub(super) const WORDMARK_ASPECT: f32 = 488.0 / 221.0;

const PNG_LOGS: &[u8] = include_bytes!("../../../feature-bigpicture/assets/intro-logs.png");
const PNG_SWORD: &[u8] = include_bytes!("../../../feature-bigpicture/assets/intro-sword.png");
const PNG_IGNITE_0: &[u8] =
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-ignite-0.png");
const PNG_IGNITE_1: &[u8] =
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-ignite-1.png");
const PNG_FIRE: [&[u8]; 8] = [
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-0.png"),
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-1.png"),
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-2.png"),
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-3.png"),
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-4.png"),
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-5.png"),
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-6.png"),
    include_bytes!("../../../feature-bigpicture/assets/intro-fire-7.png"),
];

fn decode_png_bgra(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    // GPUI's RenderImage expects premultiplied-compatible BGRA channel order.
    for px in rgba.as_chunks_mut::<4>().0.iter_mut() {
        px.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
}

/// Build a smooth radial-gradient BGRA `RenderImage` in memory so glow & flash
/// render immediately on frame 0 with zero SVG rasterization delay.
fn build_radial_bgra(size: u32, stops: &[(f32, [f32; 4])]) -> Arc<RenderImage> {
    let mut buf = image::RgbaImage::new(size, size);
    let half = (size as f32) * 0.5;
    for y in 0..size {
        let dy = (y as f32 + 0.5 - half) / half;
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / half;
            // Fade strictly to 0 by 88% radius so the outer 6+ texels are pure
            // transparent zero, preventing GPU sprite-atlas bilinear bleed.
            let r = ((dx * dx + dy * dy).sqrt() / 0.88).clamp(0.0, 1.0);
            let mut color = stops[stops.len() - 1].1;
            for win in stops.windows(2) {
                let ((r0, c0), (r1, c1)) = (win[0], win[1]);
                if r >= r0 && r <= r1 {
                    let u = if r1 > r0 { (r - r0) / (r1 - r0) } else { 0.0 };
                    color = std::array::from_fn(|i| c0[i] + (c1[i] - c0[i]) * u);
                    break;
                }
            }
            let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            buf.put_pixel(
                x,
                y,
                image::Rgba([
                    to_u8(color[2]),
                    to_u8(color[1]),
                    to_u8(color[0]),
                    to_u8(color[3]),
                ]),
            );
        }
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}

/// Build the boot-only `irori` SVG wordmark with an inline `<mask>` LCD
/// pixel-matrix grid applied strictly to the vector glyphs (zero rectangle or
/// bleed over the warm hearth glow behind it).
pub fn build_lcd_wordmark_svg() -> String {
    const LCD_DEFS: &str = concat!(
        "  <defs>\n",
        "    <pattern id=\"lcd_grid\" width=\"6.0\" height=\"6.0\" patternUnits=\"userSpaceOnUse\">\n",
        "      <rect width=\"6.0\" height=\"6.0\" fill=\"#ffffff\"/>\n",
        "      <path d=\"M 6.0 0 L 0 0 0 6.0\" fill=\"none\" stroke=\"#efefef\" stroke-width=\"1.2\"/>\n",
        "    </pattern>\n",
        "    <mask id=\"lcd_mask\">\n",
        "      <rect x=\"-16\" y=\"-16\" width=\"488\" height=\"221\" fill=\"url(#lcd_grid)\"/>\n",
        "    </mask>\n",
    );
    WORDMARK_SVG
        .replacen("<svg ", r#"<svg width="488" height="221" "#, 1)
        .replacen("  <defs>\n", LCD_DEFS, 1)
        .replace("currentColor", "#f5efe6")
        .replacen("  <g>\n", "  <g mask=\"url(#lcd_mask)\">\n", 1)
}

/// Pre-decoded splash GPU textures, evicted cleanly once the splash ends.
#[derive(Clone)]
pub struct IntroAssets {
    pub logs: Arc<RenderImage>,
    pub sword: Arc<RenderImage>,
    pub ignite_0: Arc<RenderImage>,
    pub ignite_1: Arc<RenderImage>,
    pub fire: [Arc<RenderImage>; 8],
    pub glow: Arc<RenderImage>,
    pub flash: Arc<RenderImage>,
    pub wordmark: Arc<Image>,
}

impl IntroAssets {
    pub fn decode() -> Option<Self> {
        let glow = build_radial_bgra(
            256,
            &[
                (0.00, [1.00, 0.81, 0.44, 0.58]),
                (0.24, [0.96, 0.48, 0.13, 0.34]),
                (0.52, [0.66, 0.15, 0.09, 0.14]),
                (0.78, [0.22, 0.04, 0.05, 0.04]),
                (1.00, [0.00, 0.00, 0.00, 0.00]),
            ],
        );
        let flash = build_radial_bgra(
            160,
            &[
                (0.00, [1.00, 0.97, 0.84, 0.95]),
                (0.28, [1.00, 0.82, 0.39, 0.52]),
                (0.60, [0.96, 0.47, 0.14, 0.16]),
                (1.00, [0.00, 0.00, 0.00, 0.00]),
            ],
        );
        let fire = PNG_FIRE
            .into_iter()
            .map(decode_png_bgra)
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        let wordmark = Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            build_lcd_wordmark_svg().into_bytes(),
        ));
        Some(Self {
            logs: decode_png_bgra(PNG_LOGS)?,
            sword: decode_png_bgra(PNG_SWORD)?,
            ignite_0: decode_png_bgra(PNG_IGNITE_0)?,
            ignite_1: decode_png_bgra(PNG_IGNITE_1)?,
            fire,
            glow,
            flash,
            wordmark,
        })
    }

    pub fn all(&self) -> Vec<Arc<RenderImage>> {
        let mut out = Vec::with_capacity(14);
        out.extend([
            self.logs.clone(),
            self.sword.clone(),
            self.ignite_0.clone(),
            self.ignite_1.clone(),
            self.glow.clone(),
            self.flash.clone(),
        ]);
        out.extend(self.fire.iter().cloned());
        out
    }

    pub fn active_bonfire_frame(&self, t: f32) -> Arc<RenderImage> {
        let secs_since_impact = (t - IMPACT_T).max(0.0) * FULL_DURATION.as_secs_f32();
        if secs_since_impact < 0.065 {
            self.ignite_0.clone()
        } else if secs_since_impact < 0.135 {
            self.ignite_1.clone()
        } else {
            let loop_secs = secs_since_impact - 0.135;
            let idx = ((loop_secs * FIRE_FPS) as usize) % self.fire.len();
            self.fire[idx].clone()
        }
    }
}
