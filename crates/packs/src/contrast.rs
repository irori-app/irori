//! WCAG 2.1 contrast ratio checks, `#RRGGBBAA` alpha compositing, color space
//! conversions, and automatic foreground adjustment for declarative packs.

use anyhow::{Result, bail};

/// Minimum WCAG AA contrast ratio for normal body text.
pub const WCAG_TEXT_MIN: f64 = 4.5;
/// Minimum WCAG AA contrast ratio for large text and UI components.
pub const WCAG_UI_MIN: f64 = 3.0;
/// Enhanced WCAG AAA contrast target used when `contrast_boost` is maximized.
pub const WCAG_ENHANCED_TEXT_MIN: f64 = 7.0;

/// Parse `#RRGGBB` or `#RRGGBBAA` into `(r, g, b, a)` sRGB bytes.
pub fn parse_hex_rgba(raw: &str) -> Result<(u8, u8, u8, u8)> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !hex.is_ascii() || (hex.len() != 6 && hex.len() != 8) {
        bail!("invalid hex color `{raw}` (expected #RRGGBB or #RRGGBBAA)");
    }
    let r = u8::from_str_radix(hex.get(0..2).unwrap_or_default(), 16)?;
    let g = u8::from_str_radix(hex.get(2..4).unwrap_or_default(), 16)?;
    let b = u8::from_str_radix(hex.get(4..6).unwrap_or_default(), 16)?;
    let a = if hex.len() == 8 {
        u8::from_str_radix(hex.get(6..8).unwrap_or_default(), 16)?
    } else {
        0xFF
    };
    Ok((r, g, b, a))
}

/// Parse `#RGB`, `#RRGGBB`, or `#RRGGBBAA` into `(r, g, b, a)` sRGB bytes.
pub fn parse_hex_lenient(raw: &str) -> Result<(u8, u8, u8, u8)> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.is_ascii() && hex.len() == 3 {
        let r = u8::from_str_radix(hex.get(0..1).unwrap_or_default(), 16)? * 17;
        let g = u8::from_str_radix(hex.get(1..2).unwrap_or_default(), 16)? * 17;
        let b = u8::from_str_radix(hex.get(2..3).unwrap_or_default(), 16)? * 17;
        return Ok((r, g, b, 0xFF));
    }
    parse_hex_rgba(raw)
}

/// Parse `#RRGGBB` or `#RRGGBBAA` into `(r, g, b)` sRGB bytes.
pub fn parse_hex_rgb(raw: &str) -> Result<(u8, u8, u8)> {
    let (r, g, b, _) = parse_hex_rgba(raw)?;
    Ok((r, g, b))
}

/// Format an opaque RGB color as lowercase `#rrggbb`.
pub fn format_hex_rgb(rgb: (u8, u8, u8)) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

/// Format an RGBA color as `#rrggbb` when opaque or `#rrggbbaa` when translucent.
pub fn format_hex_rgba(rgba: (u8, u8, u8, u8)) -> String {
    if rgba.3 == 0xFF {
        format_hex_rgb((rgba.0, rgba.1, rgba.2))
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", rgba.0, rgba.1, rgba.2, rgba.3)
    }
}

/// Composite an sRGB foreground color with alpha over an opaque sRGB background.
pub fn composite_over(fg: (u8, u8, u8, u8), bg: (u8, u8, u8)) -> (u8, u8, u8) {
    if fg.3 == 255 {
        return (fg.0, fg.1, fg.2);
    }
    if fg.3 == 0 {
        return bg;
    }
    let a = f64::from(fg.3) / 255.0;
    let blend = |f: u8, b: u8| -> u8 {
        (f64::from(f) * a + f64::from(b) * (1.0 - a))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (blend(fg.0, bg.0), blend(fg.1, bg.1), blend(fg.2, bg.2))
}

fn srgb_channel(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.03928 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Relative luminance per WCAG 2.1 (`0.0` black ..= `1.0` white).
pub fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
    0.2126 * srgb_channel(rgb.0) + 0.7152 * srgb_channel(rgb.1) + 0.0722 * srgb_channel(rgb.2)
}

/// Return `true` when `rgb` is visually dark (luminance below 0.20).
pub fn is_dark_rgb(rgb: (u8, u8, u8)) -> bool {
    relative_luminance(rgb) < 0.20
}

/// Contrast ratio in `[1.0, 21.0]` per WCAG 2.1.
pub fn contrast_ratio(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Effective WCAG contrast ratio for possibly translucent `#RRGGBBAA` pairs.
///
/// When the background itself is translucent, evaluates the worst case over
/// black and white backdrops so nearly invisible surfaces cannot pass.
pub fn effective_contrast_ratio(fg: (u8, u8, u8, u8), bg: (u8, u8, u8, u8)) -> f64 {
    if bg.3 == 255 {
        let bg_rgb = (bg.0, bg.1, bg.2);
        let eff_fg = composite_over(fg, bg_rgb);
        contrast_ratio(eff_fg, bg_rgb)
    } else {
        let on_black_bg = composite_over(bg, (0, 0, 0));
        let on_white_bg = composite_over(bg, (255, 255, 255));
        let r_black = contrast_ratio(composite_over(fg, on_black_bg), on_black_bg);
        let r_white = contrast_ratio(composite_over(fg, on_white_bg), on_white_bg);
        r_black.min(r_white)
    }
}

/// Validate that a foreground/background hex pair satisfies `min_ratio`.
pub fn validate_palette_pair(
    pair_name: &str,
    fg_hex: &str,
    bg_hex: &str,
    min_ratio: f64,
) -> Result<f64> {
    let fg = parse_hex_rgba(fg_hex)?;
    let bg = parse_hex_rgba(bg_hex)?;
    let ratio = effective_contrast_ratio(fg, bg);
    if ratio < min_ratio {
        bail!(
            "palette contrast too low for `{pair_name}` ({fg_hex} on {bg_hex}): {ratio:.2}:1 (minimum {min_ratio:.1}:1)"
        );
    }
    Ok(ratio)
}

/// Adjust opaque `fg` toward white or black until `contrast_ratio(out, bg) >= min_ratio`.
pub fn adjust_foreground_for_contrast(
    fg: (u8, u8, u8),
    bg: (u8, u8, u8),
    min_ratio: f64,
) -> (u8, u8, u8) {
    if contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let target = if contrast_ratio((255, 255, 255), bg) >= contrast_ratio((0, 0, 0), bg) {
        (255u8, 255u8, 255u8)
    } else {
        (0u8, 0u8, 0u8)
    };
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut best = target;
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        let candidate = mix_rgb(fg, target, mid);
        if contrast_ratio(candidate, bg) >= min_ratio {
            best = candidate;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
}

/// Adjust a possibly translucent foreground `fg` so that `effective_contrast_ratio(out, bg) >= min_ratio`.
///
/// Preserves alpha when the existing alpha can still satisfy `min_ratio`; raises
/// alpha to opaque when the foreground is too transparent to be legible.
pub fn adjust_rgba_for_contrast(
    fg: (u8, u8, u8, u8),
    bg: (u8, u8, u8, u8),
    min_ratio: f64,
) -> (u8, u8, u8, u8) {
    if effective_contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let bg_rgb = if bg.3 == 255 {
        (bg.0, bg.1, bg.2)
    } else {
        composite_over(bg, (0, 0, 0))
    };
    let opaque_adjusted = adjust_foreground_for_contrast((fg.0, fg.1, fg.2), bg_rgb, min_ratio);
    // Keep original alpha if the adjusted color with original alpha already passes.
    let with_orig_alpha = (
        opaque_adjusted.0,
        opaque_adjusted.1,
        opaque_adjusted.2,
        fg.3,
    );
    if effective_contrast_ratio(with_orig_alpha, bg) >= min_ratio {
        return with_orig_alpha;
    }
    // Otherwise raise alpha via binary search from `fg.3` to `255`.
    let mut lo = u16::from(fg.3);
    let mut hi = 255u16;
    let mut best_alpha = 255u8;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let cand = (
            opaque_adjusted.0,
            opaque_adjusted.1,
            opaque_adjusted.2,
            mid as u8,
        );
        if effective_contrast_ratio(cand, bg) >= min_ratio {
            best_alpha = mid as u8;
            if mid == 0 {
                break;
            }
            hi = mid - 1;
        } else {
            lo = mid + 1;
        }
    }
    (
        opaque_adjusted.0,
        opaque_adjusted.1,
        opaque_adjusted.2,
        best_alpha,
    )
}

/// Linearly blend two sRGB colors by `t` in `[0.0, 1.0]`.
pub fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| -> u8 {
        (f64::from(x) + (f64::from(y) - f64::from(x)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

/// Convert sRGB bytes to `(h, s, l)` where `h` is in `[0.0, 360.0)` and `s, l` in `[0.0, 1.0]`.
pub fn rgb_to_hsl(rgb: (u8, u8, u8)) -> (f64, f64, f64) {
    let r = f64::from(rgb.0) / 255.0;
    let g = f64::from(rgb.1) / 255.0;
    let b = f64::from(rgb.2) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let delta = max - min;
    if delta < 1e-9 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-9 {
        ((g - b) / delta) % 6.0
    } else if (max - g).abs() < 1e-9 {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    h *= 60.0;
    if h < 0.0 {
        h += 360.0;
    }
    (h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

/// Convert `(h, s, l)` (`h` in degrees, `s, l` in `[0.0, 1.0]`) to sRGB bytes.
pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let to_u8 = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (to_u8(r1), to_u8(g1), to_u8(b1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_wcag_contrast_and_auto_adjusts_failing_pairs() {
        let ratio = validate_palette_pair("text", "#FFFFFF", "#121216", WCAG_TEXT_MIN).unwrap();
        assert!(ratio > 15.0);
        assert!(validate_palette_pair("low", "#555555", "#444444", WCAG_TEXT_MIN).is_err());

        let adjusted =
            adjust_foreground_for_contrast((0x55, 0x55, 0x55), (0x44, 0x44, 0x44), WCAG_TEXT_MIN);
        assert!(contrast_ratio(adjusted, (0x44, 0x44, 0x44)) >= WCAG_TEXT_MIN);
    }

    #[test]
    fn accounts_for_alpha_channel_in_hex_colors() {
        assert!(validate_palette_pair("text", "#FFFFFF01", "#000000", WCAG_TEXT_MIN).is_err());
        assert!(validate_palette_pair("ui", "#FFFFFF02", "#000000", WCAG_UI_MIN).is_err());
        assert!(validate_palette_pair("zero", "#FFFFFF00", "#000000", WCAG_UI_MIN).is_err());

        let half = validate_palette_pair("half", "#FFFFFF80", "#000000", WCAG_TEXT_MIN).unwrap();
        assert!((WCAG_TEXT_MIN..6.0).contains(&half));

        let fixed = adjust_rgba_for_contrast((255, 255, 255, 2), (0, 0, 0, 255), WCAG_TEXT_MIN);
        assert!(effective_contrast_ratio(fixed, (0, 0, 0, 255)) >= WCAG_TEXT_MIN);
    }

    #[test]
    fn hsl_roundtrip_preserves_colors() {
        for rgb in [
            (255, 107, 44),
            (18, 16, 22),
            (243, 239, 250),
            (79, 209, 139),
        ] {
            let (h, s, l) = rgb_to_hsl(rgb);
            let back = hsl_to_rgb(h, s, l);
            assert!(rgb.0.abs_diff(back.0) <= 1);
            assert!(rgb.1.abs_diff(back.1) <= 1);
            assert!(rgb.2.abs_diff(back.2) <= 1);
        }
    }
}
