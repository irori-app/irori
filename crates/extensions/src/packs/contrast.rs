//! WCAG 2.1 contrast ratio checks and foreground auto-adjustment for
//! declarative pack palettes (`docs/EXTENSIONS.md` Section 2.1).

use anyhow::{Result, bail};

/// Minimum WCAG AA contrast ratio for normal body text.
pub const WCAG_TEXT_MIN: f64 = 4.5;
/// Minimum WCAG AA contrast ratio for large text and UI components.
pub const WCAG_UI_MIN: f64 = 3.0;

/// Parse `#RRGGBB` or `#RRGGBBAA` into `(r, g, b, a)` sRGB bytes.
pub fn parse_hex_rgba(raw: &str) -> Result<(u8, u8, u8, u8)> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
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

/// Parse `#RRGGBB` or `#RRGGBBAA` into `(r, g, b)` sRGB bytes.
pub fn parse_hex_rgb(raw: &str) -> Result<(u8, u8, u8)> {
    let (r, g, b, _) = parse_hex_rgba(raw)?;
    Ok((r, g, b))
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

/// Relative luminance per WCAG 2.1.
pub fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
    0.2126 * srgb_channel(rgb.0) + 0.7152 * srgb_channel(rgb.1) + 0.0722 * srgb_channel(rgb.2)
}

/// Contrast ratio in `[1.0, 21.0]` per WCAG 2.1.
pub fn contrast_ratio(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Validate that a foreground/background hex pair satisfies `min_ratio`.
///
/// Accounts for alpha in `#RRGGBBAA` colors by compositing foreground over
/// background (and taking the worst case across black/white backdrops when the
/// background itself is translucent).
pub fn validate_palette_pair(
    pair_name: &str,
    fg_hex: &str,
    bg_hex: &str,
    min_ratio: f64,
) -> Result<f64> {
    let fg = parse_hex_rgba(fg_hex)?;
    let bg = parse_hex_rgba(bg_hex)?;
    let ratio = if bg.3 == 255 {
        let bg_rgb = (bg.0, bg.1, bg.2);
        let eff_fg = composite_over(fg, bg_rgb);
        contrast_ratio(eff_fg, bg_rgb)
    } else {
        let on_black_bg = composite_over(bg, (0, 0, 0));
        let on_white_bg = composite_over(bg, (255, 255, 255));
        let r_black = contrast_ratio(composite_over(fg, on_black_bg), on_black_bg);
        let r_white = contrast_ratio(composite_over(fg, on_white_bg), on_white_bg);
        r_black.min(r_white)
    };
    if ratio < min_ratio {
        bail!(
            "palette contrast too low for `{pair_name}` ({fg_hex} on {bg_hex}): {ratio:.2}:1 (minimum {min_ratio:.1}:1)"
        );
    }
    Ok(ratio)
}

/// Adjust `fg` toward white or black until `contrast_ratio(out, bg) >= min_ratio`.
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
        let mix = |a: u8, b: u8| -> u8 {
            (f64::from(a) + (f64::from(b) - f64::from(a)) * mid)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        let candidate = (
            mix(fg.0, target.0),
            mix(fg.1, target.1),
            mix(fg.2, target.2),
        );
        if contrast_ratio(candidate, bg) >= min_ratio {
            best = candidate;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    best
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
        // Near-invisible white over black must fail WCAG contrast instead of passing at 21:1.
        assert!(validate_palette_pair("text", "#FFFFFF01", "#000000", WCAG_TEXT_MIN).is_err());
        assert!(validate_palette_pair("ui", "#FFFFFF01", "#000000", WCAG_UI_MIN).is_err());
        assert!(validate_palette_pair("text", "#FFFFFF02", "#000000", WCAG_TEXT_MIN).is_err());
        assert!(validate_palette_pair("ui", "#FFFFFF02", "#000000", WCAG_UI_MIN).is_err());
        assert!(validate_palette_pair("zero", "#FFFFFF00", "#000000", WCAG_UI_MIN).is_err());
        assert!(validate_palette_pair("quarter", "#FFFFFF40", "#000000", WCAG_UI_MIN).is_err());

        // Semi-transparent foreground that still composites above 4.5:1 passes.
        let half = validate_palette_pair("half", "#FFFFFF80", "#000000", WCAG_TEXT_MIN).unwrap();
        assert!((WCAG_TEXT_MIN..6.0).contains(&half));

        // Fully opaque #RRGGBBAA matches #RRGGBB.
        let opaque =
            validate_palette_pair("opaque", "#FFFFFFFF", "#000000FF", WCAG_TEXT_MIN).unwrap();
        assert!((opaque - 21.0).abs() < 0.01);

        // Translucent background is checked against worst-case light/dark backdrops.
        assert!(validate_palette_pair("clear-bg", "#FFFFFF", "#00000002", WCAG_TEXT_MIN).is_err());

        // Malformed alpha digits are rejected by both parsers.
        assert!(parse_hex_rgba("#FFFFFFZZ").is_err());
        assert!(parse_hex_rgb("#FFFFFFZZ").is_err());
    }
}
