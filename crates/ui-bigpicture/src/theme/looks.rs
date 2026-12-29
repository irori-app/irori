//! Colour and cover choices for Big Screen appearance.

use crate::theme::{CoverShape, Rgb};
use gpui_kit::SharedString;
use irori_ui::i18n::t;

/// Accent colour choices offered in the Appearance picker: colour scheme
/// default (`None`) followed by twelve evenly spaced hues around the colour
/// wheel.
pub fn accent_options() -> Vec<Option<Rgb>> {
    std::iter::once(None)
        .chain((0..12).map(|i| Some(Rgb::from_hsl(i as f32 * 30.0 + 10.0, 0.85, 0.6))))
        .collect()
}

/// Synthesize a crisp accent RGB from a 0..360 degree hue for the Hue slider.
pub fn accent_from_hue(hue_deg: u16) -> Rgb {
    Rgb::from_hsl((hue_deg % 360) as f32, 0.85, 0.6)
}

/// Extract the closest integer hue (0..359) from an existing accent RGB.
pub fn hue_from_rgb(rgb: Rgb) -> u16 {
    ((rgb.hsla().h * 360.0).round() as i32).rem_euclid(360) as u16
}

/// Human-readable label for a Big Picture [`CoverShape`].
pub fn cover_shape_label(shape: CoverShape) -> SharedString {
    t(match shape {
        CoverShape::Auto => "bigpicture.cover_shape.auto",
        CoverShape::Portrait => "bigpicture.cover_shape.portrait",
        CoverShape::Square => "bigpicture.cover_shape.square",
        CoverShape::Landscape => "bigpicture.cover_shape.landscape",
    })
}
