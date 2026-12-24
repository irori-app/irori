//! Pure HSV/RGB/WCAG colour math and cached hue-saturation wheel texture.

use gpui_kit::Hsla;

/// Backing pixel resolution of the cached hue/saturation wheel texture.
pub const WHEEL_TEX_SIZE: u32 = 256;

/// Normalize a 6-digit hex colour string (`#` optional), falling back to `fallback`.
pub fn sanitize_hex6(hex: &str, fallback: &str) -> String {
    parse_hex6(hex)
        .or_else(|| parse_hex6(fallback))
        .unwrap_or_else(|| "FFFFFF".to_string())
}

/// Convert HSV (`h` in `0..360`, `s` and `v` in `0..=1`) to 8-bit sRGB channels.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let sector = h / 60.0;
    let x = c * (1.0 - (sector % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match sector as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

/// Convert 8-bit sRGB channels to HSV (`h` in `0..360`, `s` and `v` in `0..=1`).
pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let h = if delta <= f32::EPSILON {
        0.0
    } else if (max - rf).abs() <= f32::EPSILON {
        60.0 * (((gf - bf) / delta).rem_euclid(6.0))
    } else if (max - gf).abs() <= f32::EPSILON {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    let s = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0))
}

/// Parse a 6-digit hex color string into HSV, falling back to `fallback`.
pub fn hex6_to_hsv(hex: &str, fallback: &str) -> (f32, f32, f32) {
    let clean = sanitize_hex6(hex, fallback);
    let val = u32::from_str_radix(&clean, 16).unwrap_or(0xFFFFFF);
    let r = ((val >> 16) & 0xFF) as u8;
    let g = ((val >> 8) & 0xFF) as u8;
    let b = (val & 0xFF) as u8;
    rgb_to_hsv(r, g, b)
}

/// Encode HSV as an uppercase 6-digit `RRGGBB` string without `#`.
pub fn hsv_to_hex6(h: f32, s: f32, v: f32) -> String {
    let (r, g, b) = hsv_to_rgb(h, s, v);
    format!("{r:02X}{g:02X}{b:02X}")
}

/// Encode an [`Hsla`] colour as an uppercase 6-digit `RRGGBB` string without `#`.
pub fn hsla_to_hex6(color: Hsla) -> String {
    let c = color.to_rgb();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("{:02X}{:02X}{:02X}", byte(c.r), byte(c.g), byte(c.b))
}

pub(super) fn rgb_u32(r: u8, g: u8, b: u8) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Compute the WCAG 2.1 contrast ratio (`1.0..=21.0`) between two 6-digit hex colors.
pub fn wcag_contrast_ratio(hex_a: &str, hex_b: &str) -> f32 {
    fn channel_lum(c: u8) -> f32 {
        let s = f32::from(c) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    fn rel_lum(hex: &str) -> f32 {
        let clean = sanitize_hex6(hex, "FFFFFF");
        let val = u32::from_str_radix(&clean, 16).unwrap_or(0xFFFFFF);
        let r = ((val >> 16) & 0xFF) as u8;
        let g = ((val >> 8) & 0xFF) as u8;
        let b = (val & 0xFF) as u8;
        0.2126 * channel_lum(r) + 0.7152 * channel_lum(g) + 0.0722 * channel_lum(b)
    }
    let la = rel_lum(hex_a);
    let lb = rel_lum(hex_b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Map a pointer offset `(dx, dy)` relative to the wheel center to `(hue, saturation)`.
pub fn wheel_point_to_hs(dx: f32, dy: f32, radius: f32) -> (f32, f32) {
    if radius <= f32::EPSILON {
        return (0.0, 0.0);
    }
    let dist = (dx * dx + dy * dy).sqrt();
    let sat = (dist / radius).clamp(0.0, 1.0);
    let hue = if dist <= f32::EPSILON {
        0.0
    } else {
        (-dx).atan2(dy).to_degrees().rem_euclid(360.0)
    };
    (hue, sat)
}

/// Inverse of [`wheel_point_to_hs`]: returns `(dx, dy)` offset from wheel center.
pub fn hs_to_wheel_offset(hue_deg: f32, sat: f32, radius: f32) -> (f32, f32) {
    let theta = hue_deg.to_radians();
    let r = sat.clamp(0.0, 1.0) * radius;
    (-r * theta.sin(), r * theta.cos())
}

/// True when `text` is an optional `#` followed by at most six hex digits.
pub(crate) fn is_partial_hex(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or(text);
    digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Exactly six hex digits (`#` optional) as uppercase `RRGGBB`.
pub(crate) fn parse_hex6(text: &str) -> Option<String> {
    let digits = text.trim().strip_prefix('#').unwrap_or_else(|| text.trim());
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| digits.to_ascii_uppercase())
}

/// Six digits, or three-digit shorthand expanded (`abc` becomes `AABBCC`).
pub(crate) fn parse_hex_commit(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if digits.len() == 3 && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(
            digits
                .chars()
                .flat_map(|c| [c, c])
                .collect::<String>()
                .to_ascii_uppercase(),
        );
    }
    parse_hex6(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_hsv_round_trip_preserves_primary_and_accent_colors() {
        for (r, g, b) in [
            (0x00, 0x00, 0x00),
            (0xFF, 0xFF, 0xFF),
            (0xED, 0x1C, 0x24),
            (0x76, 0xB9, 0x00),
            (0x00, 0x95, 0xFF),
            (0x2E, 0x97, 0x62),
            (0xAD, 0x64, 0xC1),
            (0x02, 0x02, 0x02),
        ] {
            let (h, s, v) = rgb_to_hsv(r, g, b);
            let (r2, g2, b2) = hsv_to_rgb(h, s, v);
            assert!(
                r.abs_diff(r2) <= 1 && g.abs_diff(g2) <= 1 && b.abs_diff(b2) <= 1,
                "round-trip drift for ({r},{g},{b}) -> ({r2},{g2},{b2})"
            );
        }
    }

    #[test]
    fn hex6_hsv_round_trip_and_fallback() {
        let (h, s, v) = hex6_to_hsv("#2e9762", "FFFFFF");
        assert_eq!(hsv_to_hex6(h, s, v), "2E9762");
        let (h_bad, s_bad, v_bad) = hex6_to_hsv("not-hex", "0095FF");
        assert_eq!(hsv_to_hex6(h_bad, s_bad, v_bad), "0095FF");
    }

    #[test]
    fn wheel_coordinates_match_cardinal_hues_and_clamp_outside_disc() {
        let r = 84.0;
        let (h_bottom, s_bottom) = wheel_point_to_hs(0.0, r, r);
        assert!(h_bottom.abs() < 0.01);
        assert!((s_bottom - 1.0).abs() < 0.01);
        let (h_top, s_top) = wheel_point_to_hs(0.0, -r, r);
        assert!((h_top - 180.0).abs() < 0.01);
        assert!((s_top - 1.0).abs() < 0.01);
        let (h_far, s_far) = wheel_point_to_hs(r * 3.0, 0.0, r);
        assert!((h_far - 270.0).abs() < 0.01);
        assert!((s_far - 1.0).abs() < 0.001);
        for (hue, sat) in [(0.0, 1.0), (60.0, 0.75), (120.0, 0.5), (240.0, 0.9)] {
            let (dx, dy) = hs_to_wheel_offset(hue, sat, r);
            let (h2, s2) = wheel_point_to_hs(dx, dy, r);
            assert!((h2 - hue).abs() < 0.1, "{hue} -> {h2}");
            assert!((s2 - sat).abs() < 0.01, "{sat} -> {s2}");
        }
    }

    #[test]
    fn partial_hex_and_parse_variants() {
        for ok in ["", "#", "#012", "012169", "#012169", "abcdef", "#ABCDEF"] {
            assert!(is_partial_hex(ok), "{ok:?} should be accepted");
        }
        for bad in ["#0121699", "#GG", "##1", "12 3", "#12 ", "0x1234"] {
            assert!(!is_partial_hex(bad), "{bad:?} should be rejected");
        }
        assert_eq!(parse_hex6("#012169").as_deref(), Some("012169"));
        assert_eq!(parse_hex6(" #2e9762\n").as_deref(), Some("2E9762"));
        assert_eq!(parse_hex6("#abc"), None);
        assert_eq!(parse_hex_commit("abc").as_deref(), Some("AABBCC"));
        assert_eq!(parse_hex_commit("#f08").as_deref(), Some("FF0088"));
        assert_eq!(parse_hex_commit("#12"), None);
    }

    #[test]
    fn typed_hex_survives_hsv_round_trip_exactly() {
        for v in (0..=0xFF_FFFFu32).step_by(251) {
            let hex = format!("{v:06X}");
            let (h, s, val) = hex6_to_hsv(&hex, "FFFFFF");
            assert_eq!(hsv_to_hex6(h, s, val), hex);
        }
        let (h, s, val) = hex6_to_hsv("012169", "FFFFFF");
        assert_eq!(hsv_to_hex6(h, s, val), "012169");
    }

    #[test]
    fn wcag_contrast_ratio_identifies_high_and_low_contrast_pairs() {
        assert!((wcag_contrast_ratio("FFFFFF", "000000") - 21.0).abs() < 0.05);
        assert!((wcag_contrast_ratio("2E9762", "2E9762") - 1.0).abs() < 0.01);
        assert!(wcag_contrast_ratio("222222", "020202") < 2.0);
        assert!(wcag_contrast_ratio("FFFFFF", "020202") > 20.0);
    }
}
