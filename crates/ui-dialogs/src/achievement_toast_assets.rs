//! Cached procedural GPU textures and exact V2 SVG icons for achievement toasts.
//!
//! Built once per process in `OnceLock` (zero disk I/O, zero `unsafe`, 0% runtime CPU):
//! `trofeu.svg` / `diamante.svg`, 110deg backdrop + elliptical halo + 4.5% grain
//! with SDF rounded corners, 1 px top specular accent bar, and `-26deg` skewed rare glint.

use std::sync::{Arc, OnceLock};

use gpui_kit::{Image, RenderImage};
pub(crate) use irori_ui_kit::achievement_toast_pose::V2Colors;
use irori_ui_kit::achievement_toast_pose::{
    diamond_svg_for_slot, rounded_rect_alpha, trophy_svg_for_slot, v2_colors_for_slot,
};

use crate::achievement_toast::RarityTier;

const fn tier_idx(tier: RarityTier) -> usize {
    match tier {
        RarityTier::Common => 0,
        RarityTier::Rare | RarityTier::VeryRare => 1,
        RarityTier::UltraRare => 2,
    }
}

pub(crate) const fn v2_colors(tier: RarityTier) -> V2Colors {
    v2_colors_for_slot(tier_idx(tier))
}

pub(crate) fn trophy_svg(tier: RarityTier) -> Arc<Image> {
    trophy_svg_for_slot(tier_idx(tier))
}

pub(crate) fn diamond_svg(tier: RarityTier) -> Arc<Image> {
    diamond_svg_for_slot(tier_idx(tier))
}

pub(crate) fn card_surface_texture(
    tier: RarityTier,
    solid: bool,
    compact: bool,
) -> Arc<RenderImage> {
    static CACHE: [OnceLock<Arc<RenderImage>>; 12] = [const { OnceLock::new() }; 12];
    let slot = (usize::from(solid) * 2 + usize::from(compact)) * 3 + tier_idx(tier);
    let (w, h) = if compact { (354, 80) } else { (436, 138) };
    Arc::clone(CACHE[slot].get_or_init(|| build_card_surface(v2_colors(tier), solid, w, h)))
}

pub(crate) fn glint_texture(tier: RarityTier) -> Arc<RenderImage> {
    static CACHE: [OnceLock<Arc<RenderImage>>; 3] = [const { OnceLock::new() }; 3];
    Arc::clone(CACHE[tier_idx(tier)].get_or_init(|| build_glint_texture(tier)))
}

fn bgra(r: f32, g: f32, b: f32, a: f32) -> image::Rgba<u8> {
    image::Rgba([
        b.round().clamp(0.0, 255.0) as u8,
        g.round().clamp(0.0, 255.0) as u8,
        r.round().clamp(0.0, 255.0) as u8,
        (a * 255.0).round().clamp(0.0, 255.0) as u8,
    ])
}

fn build_card_surface(colors: V2Colors, solid: bool, w: u32, h: u32) -> Arc<RenderImage> {
    const END: [u8; 4] = [0x0B, 0x0E, 0x15, 0xED];
    let rad = 110.0_f32.to_radians();
    let (dx, dy) = (rad.sin(), -rad.cos());
    let (hw, hh) = (w as f32 * 0.5, h as f32 * 0.5);
    let max_proj = (hw * dx.abs() + hh * dy.abs()).max(1.0);

    let mut buf = image::RgbaImage::new(w, h);
    for (x, y, pixel) in buf.enumerate_pixels_mut() {
        let mask = rounded_rect_alpha(x, y, w, h, 16.0);
        if mask <= 0.0 {
            *pixel = image::Rgba([0, 0, 0, 0]);
            continue;
        }
        let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
        let t = (((x as f32 + 0.5 - hw) * dx + (y as f32 + 0.5 - hh) * dy) / (2.0 * max_proj)
            + 0.5)
            .clamp(0.0, 1.0);
        let mut r = lerp(colors.tint_rgba[0] as f32, END[0] as f32, t);
        let mut g = lerp(colors.tint_rgba[1] as f32, END[1] as f32, t);
        let mut b = lerp(colors.tint_rgba[2] as f32, END[2] as f32, t);
        let mut a = if solid {
            1.0
        } else {
            lerp(colors.tint_rgba[3] as f32, END[3] as f32, t) / 255.0
        };

        let dist = ((u - 0.12) / 0.46).hypot((v - 0.52) / 1.45);
        if dist < 1.0 {
            let ha = 0.22 * (1.0 - dist);
            let oa = ha + a * (1.0 - ha);
            if oa > 1e-5 {
                r = (colors.halo_rgb[0] as f32 * ha + r * a * (1.0 - ha)) / oa;
                g = (colors.halo_rgb[1] as f32 * ha + g * a * (1.0 - ha)) / oa;
                b = (colors.halo_rgb[2] as f32 * ha + b * a * (1.0 - ha)) / oa;
                a = if solid { 1.0 } else { oa };
            }
        }

        let ga = 0.045 * fractal_grain(x % 130, y % 130);
        r = r * (1.0 - ga) + 255.0 * ga;
        g = g * (1.0 - ga) + 255.0 * ga;
        b = b * (1.0 - ga) + 255.0 * ga;
        *pixel = bgra(r, g, b, a * mask);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}

fn build_glint_texture(tier: RarityTier) -> Arc<RenderImage> {
    const W: u32 = 256;
    const H: u32 = 96;
    let (mid, peak) = if tier == RarityTier::UltraRare {
        ([0xD8_u8, 0xB4, 0xFE], [0xF5_u8, 0xE8, 0xFF])
    } else {
        ([0xFF_u8, 0xC1, 0x67], [0xFF_u8, 0xEB, 0xBE])
    };
    let skew = (-26.0_f32).to_radians().tan();
    let mut buf = image::RgbaImage::new(W, H);
    for (x, y, pixel) in buf.enumerate_pixels_mut() {
        let sx = (x as f32 + 0.5) / W as f32
            - skew * ((y as f32 + 0.5) / H as f32 - 0.5) * (H as f32 / W as f32);
        let (r, g, b, a) = if sx <= 0.31 || sx >= 0.61 {
            (0.0, 0.0, 0.0, 0.0)
        } else if sx < 0.42 {
            (
                mid[0] as f32,
                mid[1] as f32,
                mid[2] as f32,
                0.04 * (sx - 0.31) / 0.11,
            )
        } else if sx < 0.50 {
            let t = (sx - 0.42) / 0.08;
            (
                lerp(mid[0] as f32, peak[0] as f32, t),
                lerp(mid[1] as f32, peak[1] as f32, t),
                lerp(mid[2] as f32, peak[2] as f32, t),
                lerp(0.04, 0.145, t),
            )
        } else {
            (
                peak[0] as f32,
                peak[1] as f32,
                peak[2] as f32,
                0.145 * (1.0 - (sx - 0.50) / 0.11),
            )
        };
        *pixel = bgra(r, g, b, a);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn fractal_grain(x: u32, y: u32) -> f32 {
    (hash2(x, y, 0x9E37_79B9) * 0.57
        + hash2(x / 2, y / 2, 0x85EB_CA6B) * 0.29
        + hash2(x / 4, y / 4, 0xC2B2_AE35) * 0.14)
        .clamp(0.0, 1.0)
}

fn hash2(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x.wrapping_mul(0x27D4_EB2D) ^ y.wrapping_mul(0x1656_67B1) ^ seed;
    h = (h ^ (h >> 15)).wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 13)).wrapping_mul(0xC2B2_AE35);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}
