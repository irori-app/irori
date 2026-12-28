//! Hero banner opacity and gradient veil curves for dark and light themes.

/// Opacity and vertical veil stops for the Game Page hero banner image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HeroBannerStyle {
    pub media: irori_ui::pack_theme::media::Hero,
    /// Image element opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Top stop of the primary vertical gradient veil (`c.bg.opacity(top_veil)` at 0%).
    pub top_veil: f32,
    /// Mid stop of the primary vertical gradient veil (`c.bg.opacity(mid_veil)` at 64%).
    pub mid_veil: f32,
}

/// Compute hero banner image opacity and background veil stops for `is_dark`
/// and `strength` (`0..=100`). Returns `None` at `0` so the banner image is
/// hidden cleanly.
///
/// At default `strength = 70`:
/// - dark theme preserves `(0.64, 0.22, 0.65)`;
/// - light theme lifts banner visibility from the legacy dim `(0.26, 0.46, 0.80)`
///   to `(0.648, 0.202, 0.598)` while keeping WCAG AA contrast over the bottom
///   veil where the heading and action bar sit.
pub(super) fn hero_banner_style(is_dark: bool, strength: u32) -> Option<HeroBannerStyle> {
    let clamped = strength.min(100);
    if clamped == 0 {
        return None;
    }
    let s = clamped as f32 / 100.0;
    if is_dark {
        Some(HeroBannerStyle {
            media: Default::default(),
            opacity: 0.15 + 0.70 * s,
            top_veil: 0.50 - 0.40 * s,
            mid_veil: 0.86 - 0.30 * s,
        })
    } else {
        Some(HeroBannerStyle {
            media: Default::default(),
            opacity: 0.20 + 0.64 * s,
            top_veil: 0.44 - 0.34 * s,
            mid_veil: 0.78 - 0.26 * s,
        })
    }
}
